use akaito_server::{behind_proxy, router};
use std::{env, net::SocketAddr, path::PathBuf, process::ExitCode};
use tokio::net::TcpListener;

#[tokio::main]
async fn main() -> ExitCode {
    if let Err(message) = serve().await {
        eprintln!("{message}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

async fn serve() -> Result<(), &'static str> {
    let setting = |key, default: &str| match env::var(key) {
        Ok(value) => Ok(value),
        Err(env::VarError::NotPresent) => Ok(default.to_owned()),
        Err(_) => Err("Invalid environment setting. 환경 변수 형식이 잘못되었습니다."),
    };
    let bind: SocketAddr = setting("AKAITO_BIND", "127.0.0.1:3210")?
        .parse()
        .map_err(|_| "Invalid AKAITO_BIND. AKAITO_BIND 주소가 잘못되었습니다.")?;
    let origin = setting("AKAITO_ORIGIN", "http://localhost:3210")?;
    let data = PathBuf::from(setting("AKAITO_DATA_DIR", ".akaito")?);
    let web = PathBuf::from(setting("AKAITO_WEB_DIR", "web/dist")?);
    let listener = TcpListener::bind(bind)
        .await
        .map_err(|_| "Cannot listen on AKAITO_BIND. AKAITO_BIND 주소에서 수신할 수 없습니다.")?;
    let app = router(bind, &origin, &data, &web, setting("AKAITO_PEPPER", "")?).await?;
    let app = match setting("AKAITO_TRUST_PROXY", "0")?.as_str() {
        "0" => app,
        "1" => behind_proxy(app),
        _ => {
            return Err(
                "Set AKAITO_TRUST_PROXY to 0 or 1. AKAITO_TRUST_PROXY는 0 또는 1로 지정하세요.",
            );
        }
    };
    println!("Akaito · {origin}");
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .await
    .map_err(|_| "Server stopped unexpectedly. 서버가 예기치 않게 종료되었습니다.")
}
