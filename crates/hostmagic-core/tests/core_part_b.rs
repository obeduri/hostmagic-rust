use bytes::Bytes;
use hostmagic_core::hosts::{extract_external_hosts_entries, extract_hostmagic_blocks};
use hostmagic_core::port::allocate_unique_ports;
use hostmagic_core::port_killer::{
    check_and_clean_next_lock, find_process_on_port, is_process_alive,
};
use hostmagic_core::process::{LogStore, ProcessManager, ProcessManagerOptions, strip_ansi};
use hostmagic_core::proxy::{
    GatewayConfig, GatewayHandle, is_gateway_running, register_with_gateway,
    unregister_from_gateway,
};
use hostmagic_core::registry::load_custom_routes_in;
use hostmagic_core::types::{
    HostmagicConfig, ProjectRegistration, ProxyRoute, ServiceConfig, ServiceType,
};
use http_body_util::Full;
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper::{Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::fs;
use std::net::SocketAddr;
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

async fn spawn_mock_http_server(
    handler: impl Fn(Request<Incoming>) -> Response<Full<Bytes>> + Send + Sync + 'static,
) -> (u16, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let handler = std::sync::Arc::new(handler);

    let join = tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                break;
            };
            let h = handler.clone();
            tokio::spawn(async move {
                let io = TokioIo::new(stream);
                let _ = hyper::server::conn::http1::Builder::new()
                    .serve_connection(
                        io,
                        service_fn(move |req| {
                            let resp = h(req);
                            async move { Ok::<_, hyper::Error>(resp) }
                        }),
                    )
                    .await;
            });
        }
    });
    (port, join)
}

#[tokio::test]
async fn port_killer_checks_alive_pids_and_cleans_stale_next_locks() {
    assert!(is_process_alive(std::process::id()));
    assert!(!is_process_alive(99_999_999));

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let proc_info = find_process_on_port(port);
    assert!(proc_info.is_some());
    assert_eq!(proc_info.unwrap().pid, std::process::id());
    drop(listener);

    let tmp = TempDir::new().unwrap();
    let lock_dir = tmp.path().join(".next/dev");
    fs::create_dir_all(&lock_dir).unwrap();
    let lock_file = lock_dir.join("lock");
    fs::write(&lock_file, r#"{"pid": 99999999}"#).unwrap();

    let _ = check_and_clean_next_lock(tmp.path(), true).await;
    assert!(!lock_file.exists());
}

#[tokio::test]
async fn process_manager_logs_ansi_and_isolates_env() {
    let store = LogStore::new();
    let mut rx = store.subscribe();
    store.append("myapp.test", "\x1b[32mhello\x1b[0m world");
    assert_eq!(store.get("myapp.test"), vec!["\x1b[32mhello\x1b[0m world"]);
    assert_eq!(strip_ansi("\x1b[32mhello\x1b[0m world"), "hello world");
    let ev = rx.recv().await.unwrap();
    assert_eq!(ev.target, "myapp.test");

    let cfg = HostmagicConfig {
        schema: None,
        name: "myapp".into(),
        tld: Some("test".into()),
        autostart: None,
        icon: None,
        color: None,
        services: vec![
            ServiceConfig {
                name: "frontend".into(),
                path: "frontend".into(),
                service_type: ServiceType::Frontend,
                domain: "myapp.test".into(),
                command: "npm run dev".into(),
                port_env_var: None,
                port: Some(41234),
                custom_env: None,
            },
            ServiceConfig {
                name: "backend".into(),
                path: "backend".into(),
                service_type: ServiceType::Backend,
                domain: "backend.myapp.test".into(),
                command: "npm run dev".into(),
                port_env_var: Some("API_PORT".into()),
                port: Some(41235),
                custom_env: Some(HashMap::from([("CUSTOM_FLAG".into(), "yes".into())])),
            },
        ],
    };

    let runtimes = hostmagic_core::process::build_service_runtime_infos(&cfg, 3000);
    assert_eq!(runtimes.len(), 2);
    assert_eq!(
        runtimes[0]
            .env
            .get("NEXT_PUBLIC_API_URL")
            .map(String::as_str),
        Some("http://backend.myapp.test")
    );
    assert_eq!(
        runtimes[0].env.get("NEXTAUTH_URL").map(String::as_str),
        Some("http://localhost:3000")
    );
    assert_eq!(
        runtimes[1].env.get("API_PORT").map(String::as_str),
        Some("41235")
    );
    assert_eq!(
        runtimes[1].env.get("CORS_ORIGIN").map(String::as_str),
        Some("http://myapp.test")
    );
    assert_eq!(
        runtimes[1].env.get("CUSTOM_FLAG").map(String::as_str),
        Some("yes")
    );

    let pm = ProcessManager::new(ProcessManagerOptions {
        quiet: true,
        gateway_port: None,
        log_store: Some(store.clone()),
    });
    assert!(pm.is_quiet());
    pm.stop_all().await;
}

#[tokio::test]
async fn proxy_routes_domains_oauth_websockets_logs_and_custom_routes() {
    let reg_dir = TempDir::new().unwrap();

    // Mock frontend HTTP server
    let (front_port, front_task) = spawn_mock_http_server(|req| {
        let path = req.uri().path_and_query().map(|p| p.as_str()).unwrap_or("/");
        if path.starts_with("/api/auth/signin/google") {
            return Response::builder()
                .status(StatusCode::FOUND)
                .header(
                    "Location",
                    "https://accounts.google.com/o/oauth2/v2/auth?client_id=c123&redirect_uri=http://myapp.test/api/auth/callback/google&response_type=code&state=s1",
                )
                .body(Full::new(Bytes::new()))
                .unwrap();
        }
        if path.starts_with("/api/auth/check-headers") {
            let body = json!({
                "origin": req.headers().get("origin").and_then(|v| v.to_str().ok()),
                "referer": req.headers().get("referer").and_then(|v| v.to_str().ok()),
                "forwardedHost": req.headers().get("x-forwarded-host").and_then(|v| v.to_str().ok()),
                "cookie": req.headers().get("cookie").and_then(|v| v.to_str().ok()),
            });
            return Response::builder()
                .status(StatusCode::OK)
                .header("Content-Type", "application/json")
                .body(Full::new(Bytes::from(body.to_string())))
                .unwrap();
        }
        if path.starts_with("/api/auth/redirect-test") {
            return Response::builder()
                .status(StatusCode::FOUND)
                .header("Location", "http://localhost:3000/api/auth/signin")
                .header(
                    "Set-Cookie",
                    "__Secure-next-auth.session-token=secure123; Path=/; Secure; Domain=localhost",
                )
                .body(Full::new(Bytes::new()))
                .unwrap();
        }
        if path.starts_with("/_next/webpack-hmr") {
            let body = json!({
                "service": "frontend-hmr",
                "origin": req.headers().get("origin").and_then(|v| v.to_str().ok()),
                "forwardedHost": req.headers().get("x-forwarded-host").and_then(|v| v.to_str().ok()),
            });
            return Response::builder()
                .status(StatusCode::OK)
                .header("Content-Type", "application/json")
                .body(Full::new(Bytes::from(body.to_string())))
                .unwrap();
        }
        let body = json!({ "service": "frontend", "path": path });
        Response::builder()
            .status(StatusCode::OK)
            .header("Content-Type", "application/json")
            .body(Full::new(Bytes::from(body.to_string())))
            .unwrap()
    })
    .await;

    // Mock backend HTTP server
    let (back_port, back_task) = spawn_mock_http_server(|req| {
        let path = req
            .uri()
            .path_and_query()
            .map(|p| p.as_str())
            .unwrap_or("/");
        let body = json!({
            "service": "backend",
            "path": path,
            "origin": req.headers().get("origin").and_then(|v| v.to_str().ok()),
        });
        Response::builder()
            .status(StatusCode::OK)
            .header("Content-Type", "application/json")
            .body(Full::new(Bytes::from(body.to_string())))
            .unwrap()
    })
    .await;

    // Mock raw WebSocket upgrade echo server
    let ws_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let ws_port = ws_listener.local_addr().unwrap().port();
    let ws_task = tokio::spawn(async move {
        if let Ok((mut sock, _)) = ws_listener.accept().await {
            let mut buf = [0u8; 2048];
            let n = sock.read(&mut buf).await.unwrap_or(0);
            let req_text = String::from_utf8_lossy(&buf[..n]);
            if req_text.contains("Upgrade: websocket") {
                let _ = sock
                    .write_all(b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\r\n")
                    .await;
                let mut frame = [0u8; 64];
                if let Ok(m) = sock.read(&mut frame).await
                    && m > 0
                {
                    let _ = sock.write_all(&frame[..m]).await;
                }
            }
        }
    });

    let gw_ports = allocate_unique_ports(2, &[]);
    let proxy_port = gw_ports[0];
    let oauth_port = gw_ports[1];

    let gw = GatewayHandle::start(
        GatewayConfig {
            port: proxy_port,
            oauth_port,
            registry_dir: reg_dir.path().to_path_buf(),
            sync_hosts_on_route_change: false,
            show_project_logs: false,
            focus_app_port: None,
        },
        Some(ProjectRegistration {
            name: "myapp".into(),
            routes: vec![
                ProxyRoute {
                    domain: "myapp.test".into(),
                    target_port: front_port,
                    service_name: Some("frontend".into()),
                    service_type: Some("frontend".into()),
                },
                ProxyRoute {
                    domain: "backend.myapp.test".into(),
                    target_port: back_port,
                    service_name: Some("backend".into()),
                    service_type: Some("backend".into()),
                },
                ProxyRoute {
                    domain: "ws.myapp.test".into(),
                    target_port: ws_port,
                    service_name: Some("ws".into()),
                    service_type: Some("custom".into()),
                },
            ],
            frontend_port: Some(front_port),
            owner: Some("gateway".into()),
            owner_pid: None,
            path: None,
        }),
        None,
    )
    .await
    .unwrap();

    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();

    assert!(is_gateway_running(proxy_port).await);

    // 1. Host routing
    let r1: Value = client
        .get(format!("http://127.0.0.1:{proxy_port}/home"))
        .header("Host", "myapp.test")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(r1["service"], "frontend");
    assert_eq!(r1["path"], "/home");

    // 2. Backend CORS Origin preservation
    let r2: Value = client
        .get(format!("http://127.0.0.1:{proxy_port}/api/cors-test"))
        .header("Host", "backend.myapp.test")
        .header("Origin", "http://myapp.test")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(r2["service"], "backend");
    assert_eq!(r2["origin"], "http://myapp.test");

    // 3. HMR Origin normalization + unbuffered Cache-Control
    let hmr_res = client
        .get(format!("http://127.0.0.1:{proxy_port}/_next/webpack-hmr"))
        .header("Host", "myapp.test")
        .header("Origin", "http://myapp.test")
        .send()
        .await
        .unwrap();
    assert!(
        hmr_res
            .headers()
            .get("cache-control")
            .unwrap()
            .to_str()
            .unwrap()
            .contains("no-store")
    );
    let hmr_json: Value = hmr_res.json().await.unwrap();
    assert_eq!(hmr_json["origin"], format!("http://127.0.0.1:{front_port}"));
    assert_eq!(hmr_json["forwardedHost"], "myapp.test");

    // 4. OAuth initiation rewrite (.test -> localhost:<oauth_port>)
    let oauth_init = client
        .get(format!(
            "http://127.0.0.1:{proxy_port}/api/auth/signin/google"
        ))
        .header("Host", "myapp.test")
        .send()
        .await
        .unwrap();
    assert_eq!(oauth_init.status(), 302);
    let loc = oauth_init
        .headers()
        .get("location")
        .unwrap()
        .to_str()
        .unwrap();
    assert!(!loc.contains("myapp.test"));
    assert!(
        loc.contains(&format!("localhost%3A{oauth_port}"))
            || loc.contains(&format!("localhost:{oauth_port}"))
    );

    // 5. OAuth bridge callback on oauth_port -> 302 back to myapp.test
    let cb = client
        .get(format!(
            "http://127.0.0.1:{oauth_port}/api/auth/callback/google?code=abc&state=s1"
        ))
        .header("Host", format!("localhost:{oauth_port}"))
        .header("Cookie", "custom_oauth_state=xyz123")
        .send()
        .await
        .unwrap();
    assert_eq!(cb.status(), 302);
    assert_eq!(
        cb.headers().get("location").unwrap().to_str().unwrap(),
        "http://myapp.test/api/auth/callback/google?code=abc&state=s1"
    );
    let set_cookie = cb.headers().get("set-cookie").unwrap().to_str().unwrap();
    assert!(set_cookie.contains("custom_oauth_state=xyz123"));

    // 6. Auth header masking & cookie mirroring + Set-Cookie sanitization
    let auth_hdrs: Value = client
        .get(format!(
            "http://127.0.0.1:{proxy_port}/api/auth/check-headers"
        ))
        .header("Host", "myapp.test")
        .header("Origin", "http://myapp.test")
        .header("Referer", "http://myapp.test/login")
        .header("Cookie", "next-auth.session-token=tok")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(
        auth_hdrs["forwardedHost"],
        format!("localhost:{oauth_port}")
    );
    assert_eq!(
        auth_hdrs["origin"],
        format!("http://localhost:{oauth_port}")
    );
    assert!(
        auth_hdrs["cookie"]
            .as_str()
            .unwrap()
            .contains("__Secure-next-auth.session-token=tok")
    );

    let redir_san = client
        .get(format!(
            "http://127.0.0.1:{proxy_port}/api/auth/redirect-test"
        ))
        .header("Host", "myapp.test")
        .send()
        .await
        .unwrap();
    assert_eq!(
        redir_san
            .headers()
            .get("location")
            .unwrap()
            .to_str()
            .unwrap(),
        "http://myapp.test/api/auth/signin"
    );
    let san_cookie = redir_san
        .headers()
        .get("set-cookie")
        .unwrap()
        .to_str()
        .unwrap();
    assert!(san_cookie.contains("next-auth.session-token=secure123"));
    assert!(!san_cookie.contains("__Secure-"));

    // 7. WebSocket upgrade bidirectional tunnel
    let addr: SocketAddr = format!("127.0.0.1:{proxy_port}").parse().unwrap();
    let mut ws_sock = tokio::net::TcpStream::connect(addr).await.unwrap();
    ws_sock
        .write_all(
            b"GET /ws HTTP/1.1\r\nHost: ws.myapp.test\r\nConnection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n",
        )
        .await
        .unwrap();
    let mut ws_buf = [0u8; 512];
    let n = ws_sock.read(&mut ws_buf).await.unwrap();
    assert!(String::from_utf8_lossy(&ws_buf[..n]).contains("101 Switching Protocols"));
    ws_sock.write_all(b"ping-hmr").await.unwrap();
    let mut echo = [0u8; 8];
    ws_sock.read_exact(&mut echo).await.unwrap();
    assert_eq!(&echo, b"ping-hmr");

    // 8. Dynamic register/unregister + CLI owner tracking
    assert!(
        register_with_gateway(
            proxy_port,
            &ProjectRegistration {
                name: "cli-app".into(),
                routes: vec![ProxyRoute {
                    domain: "cli-app.test".into(),
                    target_port: back_port,
                    service_name: Some("api".into()),
                    service_type: Some("backend".into()),
                }],
                frontend_port: None,
                owner: Some("cli".into()),
                owner_pid: Some(12345),
                path: None,
            },
        )
        .await
    );
    let cli_res = client
        .get(format!("http://127.0.0.1:{proxy_port}/ping"))
        .header("Host", "cli-app.test")
        .send()
        .await
        .unwrap();
    assert_eq!(cli_res.status(), 200);
    assert!(unregister_from_gateway(proxy_port, "cli-app").await);

    // 9. Static Concrete Signal browser pages (NO web app SPA!)
    let settings_res = client
        .get(format!("http://127.0.0.1:{proxy_port}/"))
        .header("Host", "hostmagic.settings")
        .send()
        .await
        .unwrap();
    assert_eq!(settings_res.status(), 200);
    let settings_body = settings_res.text().await.unwrap();
    assert!(settings_body.contains("hostmagic://open"));
    assert!(!settings_body.contains("id=\"logModal\""));

    let missing_res = client
        .get(format!("http://127.0.0.1:{proxy_port}/"))
        .header("Host", "stopped.test")
        .send()
        .await
        .unwrap();
    assert_eq!(missing_res.status(), 404);
    assert!(
        missing_res
            .text()
            .await
            .unwrap()
            .contains("hostmagic://open?domain=stopped.test")
    );

    // 10. Custom route API + disk persistence
    let add_route = client
        .post(format!(
            "http://127.0.0.1:{proxy_port}/__hostmagic/api/routes"
        ))
        .json(&json!({
            "projectName": "custom-docs",
            "serviceName": "docs",
            "domain": "docs.test",
            "targetPort": back_port,
            "type": "custom"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(add_route.status(), 200);
    assert_eq!(load_custom_routes_in(reg_dir.path()).len(), 1);

    let del_route = client
        .delete(format!(
            "http://127.0.0.1:{proxy_port}/__hostmagic/api/routes"
        ))
        .json(&json!({ "domain": "docs.test", "projectName": "custom-docs" }))
        .send()
        .await
        .unwrap();
    assert_eq!(del_route.status(), 200);
    assert_eq!(load_custom_routes_in(reg_dir.path()).len(), 0);

    // 11. Log push + query API
    let push = client
        .post(format!(
            "http://127.0.0.1:{proxy_port}/__hostmagic/api/logs/push"
        ))
        .json(&json!({ "target": "myapp.test", "lines": ["[TEST] rust log line"] }))
        .send()
        .await
        .unwrap();
    assert_eq!(push.status(), 200);
    let logs: Value = client
        .get(format!(
            "http://127.0.0.1:{proxy_port}/__hostmagic/api/logs?target=myapp.test"
        ))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(
        logs["logs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|l| l == "[TEST] rust log line")
    );

    gw.stop().await;
    front_task.abort();
    back_task.abort();
    ws_task.abort();
}

#[tokio::test]
async fn hosts_discovery_finds_hostmagic_blocks_and_external_entries() {
    let reg_dir = TempDir::new().unwrap();
    let hosts_dir = TempDir::new().unwrap();
    let hosts_file = hosts_dir.path().join("hosts");
    let hosts_txt = "\
127.0.0.1 localhost
127.0.0.1 legacy-site.test #local dev server!
192.168.100.15 host.docker.internal
# BEGIN hostmagic:system
127.0.0.1 hostmagic.settings
# END hostmagic:system
# BEGIN hostmagic:hosts-only-app
127.0.0.1 hosts-only-app.test
127.0.0.1 api.hosts-only-app.test
# END hostmagic:hosts-only-app
";
    fs::write(&hosts_file, hosts_txt).unwrap();

    let blocks = extract_hostmagic_blocks(hosts_txt);
    assert_eq!(blocks.len(), 2);
    assert!(
        blocks
            .iter()
            .any(|(n, d)| n == "hosts-only-app" && d.len() == 2)
    );

    let ext = extract_external_hosts_entries(hosts_txt);
    assert_eq!(ext.len(), 1);
    assert_eq!(ext[0].domain, "legacy-site.test");
    assert_eq!(ext[0].comment.as_deref(), Some("local dev server!"));

    let ports = allocate_unique_ports(2, &[]);
    let gw = GatewayHandle::start(
        GatewayConfig {
            port: ports[0],
            oauth_port: ports[1],
            registry_dir: reg_dir.path().to_path_buf(),
            sync_hosts_on_route_change: false,
            show_project_logs: false,
            focus_app_port: None,
        },
        None,
        None,
    )
    .await
    .unwrap();

    let projects = gw
        .get_dashboard_projects_with(Some(&hosts_file), None)
        .await;
    assert_eq!(projects.len(), 1);
    assert_eq!(projects[0].name, "hosts-only-app");
    assert_eq!(projects[0].services.len(), 2);
    assert_eq!(projects[0].services[0].domain, "hosts-only-app.test");
    assert_eq!(projects[0].services[1].domain, "api.hosts-only-app.test");

    gw.stop().await;
}
