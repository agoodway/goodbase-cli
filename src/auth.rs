//! Signing in as a person: OAuth authorization code with PKCE and a callback
//! on this computer.

use crate::{output, product, session::Session};
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    process::{Command, Stdio},
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    task::JoinSet,
    time::timeout,
};
use url::{Host, Url};

const SCOPES: &str = "api:read api:write";
/// The server ignores the port of a loopback redirect, so any free one works.
const REDIRECT: &str = "http://127.0.0.1/callback";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const CALLBACK_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_CALLBACK: usize = 16_384;

#[derive(Deserialize)]
struct Server {
    issuer: String,
    authorization_endpoint: String,
    token_endpoint: String,
    revocation_endpoint: String,
    registration_endpoint: Option<String>,
}

#[derive(Deserialize)]
pub struct Tokens {
    pub access_token: String,
    pub refresh_token: Option<String>,
}

/// A server URL that credentials may be sent to: https, or http on this computer.
pub fn server_url(text: &str) -> Result<String> {
    let url = Url::parse(text.trim()).with_context(|| format!("'{text}' is not a URL"))?;
    let local = match url.host() {
        Some(Host::Domain(name)) => name == "localhost" || name.ends_with(".localhost"),
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    };
    ensure!(
        url.scheme() == "https" || (url.scheme() == "http" && local),
        "{text} must use https"
    );
    ensure!(
        url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none(),
        "{text} must be a plain server address"
    );
    Ok(url.as_str().trim_end_matches('/').to_owned())
}

fn http() -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(REQUEST_TIMEOUT)
        .build()?)
}

async fn discover(http: &reqwest::Client, url: &str) -> Result<Server> {
    let response = http
        .get(format!("{url}/.well-known/oauth-authorization-server"))
        .send()
        .await?;
    let server: Server = decode(response, "could not read the server's sign-in settings").await?;
    ensure!(
        server.issuer == url,
        "{url} says its address is {}. Use that address if you trust it",
        server.issuer
    );
    // Codes and tokens go to these addresses, so each must be on this server.
    let endpoints = [
        Some(&server.authorization_endpoint),
        Some(&server.token_endpoint),
        Some(&server.revocation_endpoint),
        server.registration_endpoint.as_ref(),
    ];
    for endpoint in endpoints.into_iter().flatten() {
        ensure!(
            endpoint
                .strip_prefix(url)
                .is_some_and(|path| path.starts_with('/')),
            "the server's sign-in settings point to another server"
        );
    }
    Ok(server)
}

async fn decode<T: DeserializeOwned>(response: reqwest::Response, what: &str) -> Result<T> {
    let status = response.status();
    if !status.is_success() {
        #[derive(Deserialize)]
        struct Refusal {
            error: String,
        }
        let code = response.json::<Refusal>().await.map(|body| body.error);
        bail!(
            "{what}: the server answered {} {}",
            status.as_u16(),
            code.unwrap_or_default()
        );
    }
    response
        .json()
        .await
        .map_err(|_| anyhow::anyhow!("{what}: the server's answer is not valid"))
}

async fn client_id(http: &reqwest::Client, server: &Server) -> Result<String> {
    if let Some(id) = product::OAUTH_CLIENT_ID {
        return Ok(id.to_owned());
    }
    #[derive(Deserialize)]
    struct Registration {
        client_id: String,
    }
    let endpoint = server
        .registration_endpoint
        .as_ref()
        .context("this CLI has no OAuth client, and the server does not register new ones")?;
    let response = http
        .post(endpoint)
        .json(&json!({
            "client_name": format!("{} CLI", product::NAME),
            "redirect_uris": [REDIRECT],
            "grant_types": ["authorization_code", "refresh_token"],
            "response_types": ["code"],
            "token_endpoint_auth_method": "none"
        }))
        .send()
        .await?;
    let registration: Registration = decode(response, "could not register this CLI").await?;
    Ok(registration.client_id)
}

fn random() -> Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes)
        .map_err(|error| anyhow::anyhow!("the system's random source failed: {error}"))?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

pub async fn sign_in(url: &str, open: bool, wait: Duration) -> Result<Session> {
    let http = http()?;
    let server = discover(&http, url).await?;
    let client_id = client_id(&http, &server).await?;
    let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
    let mut redirect = Url::parse(REDIRECT)?;
    let _ = redirect.set_port(Some(listener.local_addr()?.port()));
    let (verifier, state) = (random()?, random()?);
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(&verifier));
    let resource = format!("{url}/api/v1");
    let page = Url::parse_with_params(
        &server.authorization_endpoint,
        [
            ("response_type", "code"),
            ("client_id", &client_id),
            ("redirect_uri", redirect.as_str()),
            ("scope", SCOPES),
            ("state", &state),
            ("code_challenge", &challenge),
            ("code_challenge_method", "S256"),
            ("resource", &resource),
        ],
    )?;
    eprintln!("Open this page on this computer to sign in:\n\n  {page}\n");
    if open && !open_browser(page.as_str()) {
        eprintln!("The browser could not be opened. Open the page yourself.");
    }
    let code = timeout(wait, wait_for_code(&listener, &state, url))
        .await
        .with_context(|| format!("no sign-in arrived within {} seconds", wait.as_secs()))??;
    let response = http
        .post(&server.token_endpoint)
        .form(&[
            ("grant_type", "authorization_code"),
            ("client_id", &client_id),
            ("code", &code),
            ("code_verifier", &verifier),
            ("redirect_uri", redirect.as_str()),
            ("resource", &resource),
        ])
        .send()
        .await?;
    let tokens: Tokens = decode(response, "sign-in failed").await?;
    Ok(Session {
        url: url.to_owned(),
        client_id,
        access_token: tokens.access_token,
        refresh_token: tokens.refresh_token,
        account: None,
    })
}

/// New tokens, or `None` when only signing in again helps.
pub async fn refresh(session: &Session, refresh_token: &str) -> Result<Option<Tokens>> {
    let http = http()?;
    let server = discover(&http, &session.url).await?;
    let response = http
        .post(&server.token_endpoint)
        .form(&[
            ("grant_type", "refresh_token"),
            ("client_id", &session.client_id),
            ("refresh_token", refresh_token),
            ("resource", &format!("{}/api/v1", session.url)),
        ])
        .send()
        .await?;
    if matches!(response.status().as_u16(), 400 | 401) {
        return Ok(None);
    }
    decode(response, "the server refused").await.map(Some)
}

/// Revokes both tokens. The access token covers an expired refresh token.
pub async fn revoke(session: &Session) -> Result<()> {
    let http = http()?;
    let server = discover(&http, &session.url).await?;
    let tokens = session
        .refresh_token
        .iter()
        .chain([&session.access_token])
        .map(|token| {
            http.post(&server.revocation_endpoint)
                .form(&[("client_id", &session.client_id), ("token", token)])
                .send()
        });
    let mut result = Ok(());
    for request in tokens {
        match request.await {
            Ok(response) if response.status().is_success() => {}
            Ok(response) => {
                result = Err(anyhow::anyhow!(
                    "the server answered {}",
                    response.status().as_u16()
                ));
            }
            Err(error) => result = Err(error.into()),
        }
    }
    result
}

/// Waits for the browser. Browsers open spare connections that send nothing,
/// so each connection is read on its own.
async fn wait_for_code(listener: &TcpListener, state: &str, issuer: &str) -> Result<String> {
    let mut requests = JoinSet::new();
    loop {
        tokio::select! {
            accepted = listener.accept() => {
                let (stream, _) = accepted?;
                requests.spawn(timeout(CALLBACK_TIMEOUT, read_target(stream)));
            }
            Some(read) = requests.join_next(), if !requests.is_empty() => {
                let Ok(Ok(Some((stream, target)))) = read else { continue };
                let answer = read_callback(&target, state, issuer);
                let (status, text) = match &answer {
                    None => ("404 Not Found", "Nothing here."),
                    Some(Ok(_)) => ("200 OK", "You can close this page and return to the terminal."),
                    Some(Err(_)) => (
                        "400 Bad Request",
                        "Sign-in did not finish. Return to the terminal for details.",
                    ),
                };
                let _ = timeout(CALLBACK_TIMEOUT, respond(stream, status, text)).await;
                if let Some(answer) = answer {
                    return answer.context("sign-in did not finish");
                }
            }
        }
    }
}

async fn read_target(mut stream: TcpStream) -> Option<(TcpStream, String)> {
    let mut head = Vec::new();
    while !head.windows(4).any(|bytes| bytes == b"\r\n\r\n") {
        if head.len() > MAX_CALLBACK || stream.read_buf(&mut head).await.ok()? == 0 {
            return None;
        }
    }
    let head = String::from_utf8(head).ok()?;
    let target = head.strip_prefix("GET ")?.split(' ').next()?.to_owned();
    Some((stream, target))
}

/// `None` means the request does not belong to this sign-in. Any page can
/// reach this port, so such a request must not end the wait.
fn read_callback(target: &str, state: &str, issuer: &str) -> Option<Result<String>> {
    let url = Url::parse(REDIRECT).ok()?.join(target).ok()?;
    let field = |name: &str| {
        url.query_pairs()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.into_owned())
    };
    if url.path() != "/callback" || field("state").as_deref() != Some(state) {
        return None;
    }
    Some(match (field("iss"), field("error"), field("code")) {
        (iss, _, _) if iss.as_deref() != Some(issuer) => {
            Err(anyhow::anyhow!("the answer came from another server"))
        }
        (_, Some(error), _) if error == "access_denied" => {
            Err(anyhow::anyhow!("access was denied in the browser"))
        }
        (_, Some(error), _) => Err(anyhow::anyhow!(
            "the server answered {}",
            output::clean(&error)
        )),
        (_, None, Some(code)) => Ok(code),
        _ => Err(anyhow::anyhow!("the server sent no code")),
    })
}

async fn respond(mut stream: TcpStream, status: &str, text: &str) -> std::io::Result<()> {
    let page = format!(
        "<!doctype html><html lang=\"en\"><meta charset=\"utf-8\">\
         <title>{} sign-in</title><p>{text}</p></html>",
        product::NAME
    );
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\n\
         Content-Length: {}\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\n\
         Connection: close\r\n\r\n{page}",
        page.len()
    );
    stream.write_all(response.as_bytes()).await?;
    stream.shutdown().await
}

/// Opens the page without a shell, so nothing in the URL is interpreted.
fn open_browser(url: &str) -> bool {
    let mut command = if cfg!(target_os = "macos") {
        Command::new("open")
    } else if cfg!(windows) {
        let mut command = Command::new("rundll32");
        command.arg("url.dll,FileProtocolHandler");
        command
    } else {
        Command::new("xdg-open")
    };
    command
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .is_ok()
}
