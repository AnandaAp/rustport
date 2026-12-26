pub mod routes;

#[tokio::main]
async fn main() {
    // TODO(security): Wire authentication/authorization, CORS, request timeouts, rate limiting,
    // and explicit body-size limits before exposing this service beyond loopback (`127.0.0.1`).
    let app = routes::api_router();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:3000")
        .await
        .expect("bind failed");
    let _ = std::io::Write::write_all(
        &mut std::io::stdout(),
        "source — listening on http://127.0.0.1:3000\n".as_bytes(),
    );
    axum::serve(listener, app).await.expect("server error");
}
