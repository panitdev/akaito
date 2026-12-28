use akaito_server::{AuthConfig, behind_proxy, router};
use secrecy::{ExposeSecret, SecretString};
use std::{env, net::SocketAddr, path::PathBuf, process::ExitCode};
use tokio::net::TcpListener;
use url::Url;

fn optional(key: &str) -> Result<Option<String>, &'static str> {
    match env::var(key) {
        Ok(value) => Ok(Some(value)),
        Err(env::VarError::NotPresent) => Ok(None),
        Err(_) => Err("Invalid environment setting. 환경 변수 형식이 잘못되었습니다."),
    }
}

fn auth_config() -> Result<AuthConfig, &'static str> {
    let (url, token) = match (
        optional("AKAITO_PYRATITE_URL")?,
        optional("AKAITO_PYRATITE_TOKEN")?.map(SecretString::from),
    ) {
        (None, None) => {
            return Ok(AuthConfig::Embedded(
                optional("AKAITO_PEPPER")?.unwrap_or_default().into(),
            ));
        }
        (Some(url), Some(token)) => (url, token),
        _ => {
            return Err(
                "Set both AKAITO_PYRATITE_URL and AKAITO_PYRATITE_TOKEN. AKAITO_PYRATITE_URL과 AKAITO_PYRATITE_TOKEN을 함께 지정하세요.",
            );
        }
    };
    const INVALID_URL: &str =
        "Invalid AKAITO_PYRATITE_URL. AKAITO_PYRATITE_URL 주소가 잘못되었습니다.";
    let base_url = Url::parse(&url).map_err(|_| INVALID_URL)?;
    // Url normalizes away empty userinfo and repairs missing slashes.
    let authority = url
        .split_once("://")
        .filter(|(scheme, _)| scheme.eq_ignore_ascii_case(base_url.scheme()))
        .and_then(|(_, rest)| rest.split('/').next())
        .ok_or(INVALID_URL)?;
    if !matches!(base_url.scheme(), "http" | "https")
        || !base_url.has_host()
        || authority.is_empty()
        || authority.contains('@')
        || url.contains('\\')
        || url.chars().any(char::is_whitespace)
        || base_url.query().is_some()
        || base_url.fragment().is_some()
    {
        return Err(INVALID_URL);
    }
    // Match Pyratite ServiceToken::from_raw and require a single HTTP token.
    if !token
        .expose_secret()
        .strip_prefix("aeg_svc_")
        .is_some_and(|value| !value.is_empty() && value.bytes().all(|b| b.is_ascii_graphic()))
    {
        return Err("Invalid AKAITO_PYRATITE_TOKEN. AKAITO_PYRATITE_TOKEN 형식이 잘못되었습니다.");
    }
    Ok(AuthConfig::Remote {
        base_url,
        service_token: token,
    })
}

#[tokio::main]
async fn main() -> ExitCode {
    if let Err(message) = serve().await {
        eprintln!("{message}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

async fn serve() -> Result<(), &'static str> {
    let setting =
        |key, default: &str| optional(key).map(|v| v.unwrap_or_else(|| default.to_owned()));
    let bind: SocketAddr = setting("AKAITO_BIND", "127.0.0.1:3210")?
        .parse()
        .map_err(|_| "Invalid AKAITO_BIND. AKAITO_BIND 주소가 잘못되었습니다.")?;
    let origin = setting("AKAITO_ORIGIN", "http://localhost:3210")?;
    let data = PathBuf::from(setting("AKAITO_DATA_DIR", ".akaito")?);
    let web = PathBuf::from(setting("AKAITO_WEB_DIR", "web/dist")?);
    let auth = auth_config()?;
    let listener = TcpListener::bind(bind)
        .await
        .map_err(|_| "Cannot listen on AKAITO_BIND. AKAITO_BIND 주소에서 수신할 수 없습니다.")?;
    let app = router(bind, &origin, &data, &web, auth).await?;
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
