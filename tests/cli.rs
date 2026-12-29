//! Runs the built binary against a small server in this process.

use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    path::Path,
    process::{Command, Output, Stdio},
    sync::{Arc, Mutex},
    thread,
};

use serde_json::{Value, json};
use tempfile::TempDir;

#[derive(Clone, Debug)]
struct Request {
    line: String,
    headers: String,
    body: String,
}

impl Request {
    fn sends_token(&self, token: &str) -> bool {
        self.headers
            .contains(&format!("authorization: bearer {token}"))
    }
}

struct Server {
    url: String,
    requests: Arc<Mutex<Vec<Request>>>,
}

impl Server {
    /// A Goodbase server whose only valid access token is `fresh`.
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let (base, log) = (url.clone(), requests.clone());
        thread::spawn(move || {
            for stream in listener.incoming() {
                let (base, log) = (base.clone(), log.clone());
                thread::spawn(move || serve(stream.unwrap(), &base, &log));
            }
        });
        Self { url, requests }
    }

    fn sent(&self, line: &str) -> Vec<Request> {
        let requests = self.requests.lock().unwrap();
        requests
            .iter()
            .filter(|request| request.line.starts_with(line))
            .cloned()
            .collect()
    }
}

fn serve(stream: TcpStream, base: &str, log: &Mutex<Vec<Request>>) {
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    let mut headers = String::new();
    while !headers.ends_with("\r\n\r\n") && headers != "\r\n" {
        if reader.read_line(&mut headers).unwrap() == 0 {
            return;
        }
    }
    let headers = headers.to_lowercase();
    let length = headers
        .lines()
        .find_map(|line| line.strip_prefix("content-length: "))
        .map_or(0, |length| length.parse().unwrap());
    let mut body = vec![0; length];
    reader.read_exact(&mut body).unwrap();
    let request = Request {
        line,
        headers,
        body: String::from_utf8(body).unwrap(),
    };
    let (status, answer) = answer(&request, base);
    log.lock().unwrap().push(request);
    let answer = answer.to_string();
    write!(
        reader.into_inner(),
        "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
         Connection: close\r\n\r\n{answer}",
        answer.len()
    )
    .unwrap();
}

fn answer(request: &Request, base: &str) -> (u16, Value) {
    let mut words = request.line.split(' ');
    let route = (words.next().unwrap(), words.next().unwrap());
    match route {
        ("GET", "/.well-known/oauth-authorization-server") => (
            200,
            json!({
                "issuer": base,
                "authorization_endpoint": format!("{base}/oauth/authorize"),
                "token_endpoint": format!("{base}/oauth/token"),
                "revocation_endpoint": format!("{base}/oauth/revoke"),
                "registration_endpoint": format!("{base}/oauth/register"),
            }),
        ),
        ("POST", "/oauth/register") => (201, json!({"client_id": "registered"})),
        ("POST", "/oauth/revoke") => (200, json!({})),
        ("POST", "/oauth/token") if request.body.contains("refresh_token=spent") => {
            (400, json!({"error": "invalid_grant"}))
        }
        ("POST", "/oauth/token") => (
            200,
            json!({"access_token": "fresh", "refresh_token": "next", "token_type": "bearer"}),
        ),
        _ if !request.sends_token("fresh") && !request.sends_token("sk_sa_key") => {
            (401, json!({"errors": {"detail": "Unauthorized"}}))
        }
        ("GET", "/api/v1/accounts") => (
            200,
            json!({"data": [{"id": "1", "name": "Acme", "slug": "acme", "time_zone": null}]}),
        ),
        ("GET", "/api/v1/me") => (
            200,
            json!({"data": {
                "principal_kind": "user",
                "user": {"id": "1", "email": "ada@example.com", "time_zone": null},
                "service_account": null,
                "credential": {
                    "kind": "human_oauth", "id": "1", "grant_id": "1", "name": "x",
                    "scopes": [], "expires_at": "2030-01-01T00:00:00Z"
                },
                "account": {"id": "1", "name": "Acme", "slug": "acme", "time_zone": null}
            }}),
        ),
        _ => (404, json!({"errors": {"detail": "Not found"}})),
    }
}

fn starter(home: &TempDir, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_starter"));
    command
        .args(args)
        .env_remove("STARTER_URL")
        .env_remove("STARTER_ACCOUNT")
        .env_remove("STARTER_API_KEY")
        .env("STARTER_CONFIG_DIR", home.path())
        .stdin(Stdio::null());
    command
}

fn stdout(output: &Output) -> String {
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout.clone()).unwrap()
}

fn session_path(home: &TempDir) -> std::path::PathBuf {
    home.path().join("session.json")
}

fn signed_in(server: &Server, access: &str, refresh: &str) -> TempDir {
    let home = TempDir::new().unwrap();
    let session = json!({
        "url": server.url, "client_id": "registered", "access_token": access,
        "refresh_token": refresh, "account": "acme"
    });
    std::fs::write(session_path(&home), session.to_string()).unwrap();
    home
}

fn read(path: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

fn visit(address: &str) -> String {
    let url = url::Url::parse(address).unwrap();
    let mut stream = TcpStream::connect(url.socket_addrs(|| None).unwrap()[0]).unwrap();
    let target = &url[url::Position::BeforePath..];
    write!(stream, "GET {target} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    answer
}

#[test]
fn login_ignores_forged_callbacks_and_stores_a_private_session() {
    let (server, home) = (Server::start(), TempDir::new().unwrap());
    let mut child = starter(&home, &["login", "--no-browser", "--url", &server.url])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let page = BufReader::new(child.stderr.as_mut().unwrap())
        .lines()
        .map(Result::unwrap)
        .find(|line| line.contains("/oauth/authorize"))
        .unwrap();
    let page = url::Url::parse(page.trim()).unwrap();
    let field = |name: &str| {
        let pair = page.query_pairs().find(|(key, _)| key == name);
        pair.unwrap().1.into_owned()
    };
    assert_eq!(field("code_challenge_method"), "S256");
    assert_eq!(field("resource"), format!("{}/api/v1", server.url));
    let (redirect, state, issuer) = (field("redirect_uri"), field("state"), &server.url);

    // A spare browser connection that sends nothing must not hold up the answer.
    let callback = url::Url::parse(&redirect).unwrap();
    let _spare = TcpStream::connect(callback.socket_addrs(|| None).unwrap()[0]).unwrap();
    let forged = visit(&format!("{redirect}?code=evil&state=guess&iss={issuer}"));
    assert!(forged.starts_with("HTTP/1.1 404"), "{forged}");
    let real = visit(&format!("{redirect}?code=good&state={state}&iss={issuer}"));
    assert!(real.starts_with("HTTP/1.1 200"), "{real}");

    let output = child.wait_with_output().unwrap();
    assert!(stdout(&output).contains("with account acme"));
    let exchange = &server.sent("POST /oauth/token")[0].body;
    assert!(exchange.contains("code=good") && exchange.contains("code_verifier="));
    let session = read(&session_path(&home));
    assert_eq!(session["access_token"], "fresh");
    assert_eq!(session["account"], "acme");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(session_path(&home))
            .unwrap()
            .permissions();
        assert_eq!(mode.mode() & 0o777, 0o600);
    }
}

#[test]
fn commands_running_at_once_renew_an_expired_sign_in_once() {
    let server = Server::start();
    let home = signed_in(&server, "stale", "good");
    let children: Vec<_> = (0..4)
        .map(|_| {
            starter(&home, &["whoami"])
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap()
        })
        .collect();
    for child in children {
        let output = child.wait_with_output().unwrap();
        assert!(stdout(&output).contains("ada@example.com in Acme"));
    }
    assert_eq!(server.sent("POST /oauth/token").len(), 1);
    assert_eq!(read(&session_path(&home))["refresh_token"], "next");
}

#[test]
fn an_expired_sign_in_says_to_sign_in_again() {
    let server = Server::start();
    let home = signed_in(&server, "stale", "spent");
    let output = starter(&home, &["whoami"]).output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("Run 'starter login'"), "{stderr}");
}

#[test]
fn a_stored_sign_in_is_not_sent_to_another_server() {
    let (server, other) = (Server::start(), Server::start());
    let home = signed_in(&server, "fresh", "good");
    let output = starter(&home, &["whoami", "--url", &other.url])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(other.requests.lock().unwrap().is_empty());
}

#[test]
fn an_api_key_wins_over_the_sign_in_and_names_no_account() {
    let server = Server::start();
    let home = signed_in(&server, "fresh", "good");
    let run = |args: &[&str]| {
        starter(&home, args)
            .env("STARTER_API_KEY", "sk_sa_key")
            .env("STARTER_URL", &server.url)
            .output()
            .unwrap()
    };
    stdout(&run(&["whoami"]));
    let request = &server.sent("GET /api/v1/me")[0];
    assert!(request.sends_token("sk_sa_key"));
    assert!(!request.headers.contains("x-goodbase-account"));
    assert!(!run(&["whoami", "--account", "acme"]).status.success());
}

#[test]
fn logout_revokes_both_tokens_and_forgets_them() {
    let server = Server::start();
    let home = signed_in(&server, "fresh", "good");
    stdout(&starter(&home, &["logout"]).output().unwrap());
    let revoked: Vec<_> = server.sent("POST /oauth/revoke");
    assert!(
        revoked
            .iter()
            .any(|request| request.body.contains("token=good"))
    );
    assert!(
        revoked
            .iter()
            .any(|request| request.body.contains("token=fresh"))
    );
    assert!(!session_path(&home).exists());
}
