//! One cancellable network loop per binding, with independent long-poll and FIFO sender.
use super::{State, keychain, protocol::*};
use async_channel::{Receiver, Sender};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use reqwest::{Client, RequestBuilder};
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};
use tokio::time::sleep;
use uuid::Uuid;

const NETWORK: &str = "连接微信失败，请检查网络后重试。";
const TIMEOUT: &str = "连接微信超时，请重试。";
const CLOSED: &str = "连接已关闭";
const QR_EXPIRED: &str = "二维码已过期";

pub struct Outgoing {
    pub context: String,
    pub text: String,
    pub manual: bool,
}
pub enum Event {
    State(State),
    Qr(String, Arc<gpui::Image>),
    ReceiveError(Option<String>),
    Letter(Letter),
    Sent(Outgoing, Outcome<()>),
}

pub struct Connection {
    pub outbox: Sender<Outgoing>,
    pub code: Sender<String>,
    cancel: Sender<()>,
}
impl Drop for Connection {
    fn drop(&mut self) {
        self.cancel.close();
    }
}
impl Connection {
    pub fn start(restore: bool) -> Outcome<(Self, Receiver<Event>)> {
        let (tx, rx) = async_channel::bounded(16);
        let (outbox, messages) = async_channel::bounded(40);
        let (code, codes) = async_channel::bounded(1);
        let (cancel, stop) = async_channel::bounded(1);
        std::thread::Builder::new()
            .name("nullwave-wechat".into())
            .spawn(move || {
                let result = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map_err(|_| NETWORK)
                    .and_then(|rt| {
                        rt.block_on(async {
                            tokio::select! {
                                biased;
                                _=stop.recv()=>Ok(()),
                                result=run(&tx,restore,codes,messages,&stop)=>result
                            }
                        })
                    });
                if let Err(e) = result {
                    let state = if e == QR_EXPIRED {
                        State::Expired
                    } else {
                        State::Failed(e)
                    };
                    let _ = tx.send_blocking(Event::State(state));
                }
            })
            .map_err(|_| NETWORK)?;
        Ok((
            Self {
                outbox,
                code,
                cancel,
            },
            rx,
        ))
    }
}

fn network_error(e: reqwest::Error) -> &'static str {
    if e.is_timeout() { TIMEOUT } else { NETWORK }
}
async fn request(req: RequestBuilder, timeout: Duration) -> Outcome<Value> {
    let mut response = req
        .timeout(timeout)
        .header("iLink-App-Id", "bot")
        .header("iLink-App-ClientVersion", 0x02040Au32.to_string())
        .send()
        .await
        .map_err(network_error)?;
    match response.status().as_u16() {
        401 | 403 => return Err(EXPIRED),
        200..=299 => {}
        _ => return Err(NETWORK),
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(network_error)? {
        if chunk.len() > RESPONSE_LIMIT - bytes.len() {
            return Err("微信返回的数据超过大小限制。");
        }
        bytes.extend_from_slice(&chunk);
    }
    let v = serde_json::from_slice(&bytes).map_err(|_| INVALID)?;
    validate(&v)?;
    Ok(v)
}
fn post(client: &Client, account: &Credentials, endpoint: &str, mut data: Value) -> RequestBuilder {
    let nonce = u32::from_be_bytes(Uuid::new_v4().as_bytes()[..4].try_into().unwrap());
    data["base_info"] = json!({"channel_version":"2.4.10","bot_agent":"Nullwave"});
    client
        .post(format!("{}/ilink/bot/{endpoint}", base_url(&account.base)))
        .header("AuthorizationType", "ilink_bot_token")
        .bearer_auth(&account.bot_token)
        .header("X-WECHAT-UIN", STANDARD.encode(nonce.to_string()))
        .json(&data)
}
fn qr_image(text: &str) -> Outcome<Arc<gpui::Image>> {
    let code = qrcode::QrCode::new(text.as_bytes()).map_err(|_| INVALID)?;
    let image = code
        .render::<image::Luma<u8>>()
        .min_dimensions(328, 328)
        .build();
    let mut png = std::io::Cursor::new(Vec::new());
    image
        .write_to(&mut png, image::ImageFormat::Png)
        .map_err(|_| INVALID)?;
    Ok(Arc::new(gpui::Image::from_bytes(
        gpui::ImageFormat::Png,
        png.into_inner(),
    )))
}
async fn publish(tx: &Sender<Event>, event: Event) -> Outcome<()> {
    tx.send(event).await.map_err(|_| CLOSED)
}
async fn login(
    client: &Client,
    tx: &Sender<Event>,
    codes: Receiver<String>,
) -> Outcome<Credentials> {
    let v = request(
        client
            .get(format!("{DEFAULT_BASE}/ilink/bot/get_bot_qrcode"))
            .query(&[("bot_type", "3")]),
        Duration::from_secs(30),
    )
    .await?;
    let (id, content) = qr(&v)?;
    publish(tx, Event::Qr(content.into(), qr_image(content)?)).await?;
    let mut base = DEFAULT_BASE.to_string();
    let mut code: Option<String> = None;
    let mut errors = 0;
    loop {
        let mut req = client
            .get(format!("{base}/ilink/bot/get_qrcode_status"))
            .query(&[("qrcode", id)]);
        if let Some(digits) = &code {
            req = req.query(&[("verify_code", digits)])
        }
        let status = match request(req, Duration::from_secs(45)).await {
            Ok(v) => {
                errors = 0;
                pairing(&v, &base)?
            }
            Err(TIMEOUT) => continue,
            Err(e) if e == NETWORK && errors < 2 => {
                errors += 1;
                sleep(Duration::from_secs(2)).await;
                continue;
            }
            Err(e) => return Err(e),
        };
        let retry = code.take().is_some();
        let state = match status {
            Pairing::Expired => return Err(QR_EXPIRED),
            Pairing::Confirmed(account) => return Ok(account),
            Pairing::Redirect(host) => {
                base = host;
                State::Scanned
            }
            Pairing::Scanned => State::Scanned,
            Pairing::Waiting => State::Waiting,
            Pairing::Verify => {
                publish(tx, Event::State(State::Verifying(retry))).await?;
                code = Some(codes.recv().await.map_err(|_| CLOSED)?);
                State::Scanned
            }
        };
        publish(tx, Event::State(state)).await?;
        sleep(Duration::from_millis(500)).await;
    }
}
async fn run(
    tx: &Sender<Event>,
    restore: bool,
    codes: Receiver<String>,
    outbox: Receiver<Outgoing>,
    stop: &Receiver<()>,
) -> Outcome<()> {
    let client = Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .https_only(true)
        .build()
        .map_err(network_error)?;
    let account = if let Some(stored) = if restore { keychain::load()? } else { None } {
        stored
    } else {
        let account = tokio::time::timeout(Duration::from_secs(300), login(&client, tx, codes))
            .await
            .map_err(|_| QR_EXPIRED)??;
        if stop.is_closed() {
            return Ok(());
        }
        keychain::save(&account)?;
        account
    };
    if stop.is_closed() {
        return Ok(());
    }
    publish(tx, Event::State(State::Connected(account.account.clone()))).await?;
    tokio::select! {
        result=receive(&client,tx,&account)=>result,
        result=send(&client,tx,&account,outbox)=>result,
    }
}
async fn receive(client: &Client, tx: &Sender<Event>, account: &Credentials) -> Outcome<()> {
    let mut inbox = Inbox::new(now_ms());
    let mut cursor = String::new();
    let mut timeout = Duration::from_secs(40);
    let mut retry = 1;
    loop {
        let req = post(
            client,
            account,
            "getupdates",
            json!({"get_updates_buf":cursor}),
        );
        let v = match request(req, timeout).await {
            Err(EXPIRED) => return Err(EXPIRED),
            Err(TIMEOUT) => {
                if retry > 1 {
                    publish(tx, Event::ReceiveError(None)).await?;
                    retry = 1;
                }
                continue;
            }
            Err(_) => {
                publish(
                    tx,
                    Event::ReceiveError(Some(format!("接收失败，{retry} 秒后重试"))),
                )
                .await?;
                sleep(Duration::from_secs(retry)).await;
                retry = (retry * 2).min(60);
                continue;
            }
            Ok(v) => v,
        };
        if retry > 1 {
            publish(tx, Event::ReceiveError(None)).await?;
            retry = 1;
        }
        if let Some(next) = v["get_updates_buf"].as_str().filter(|v| !v.is_empty()) {
            cursor = next.into();
        }
        if let Some(ms) = v["longpolling_timeout_ms"].as_u64() {
            timeout = Duration::from_millis(ms.saturating_add(5000).clamp(10000, 90000));
        }
        for msg in v["msgs"].as_array().into_iter().flatten() {
            if let Some(letter) = inbox.accept(msg, account, now_ms()) {
                publish(tx, Event::Letter(letter)).await?;
            }
        }
        sleep(Duration::from_millis(250)).await;
    }
}
async fn send(
    client: &Client,
    tx: &Sender<Event>,
    account: &Credentials,
    outbox: Receiver<Outgoing>,
) -> Outcome<()> {
    while let Ok(item) = outbox.recv().await {
        let mut result = Ok(());
        for part in chunks(&item.text) {
            let req = post(
                client,
                account,
                "sendmessage",
                account.message(&item.context, &part),
            );
            if let Err(e) = request(req, Duration::from_secs(20)).await {
                if e == EXPIRED {
                    return Err(EXPIRED);
                }
                result = Err(e);
                break;
            }
        }
        publish(tx, Event::Sent(item, result)).await?;
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn generated_code_is_a_real_png() {
        let image = qr_image("https://example.org/qr").unwrap();
        let png = image::load_from_memory(&image.bytes).unwrap();
        assert!(png.width() >= 328);
        assert_eq!(png.width(), png.height());
    }
    #[test]
    fn outbound_request_has_scoped_origin_and_context() {
        let account = Credentials {
            user: "me".into(),
            account: "bot".into(),
            base: "https://unknown.example".into(),
            bot_token: "example".into(),
            saved_at: 0.,
        };
        let req = post(
            &Client::new(),
            &account,
            "sendmessage",
            account.message("ctx", "answer"),
        )
        .build()
        .unwrap();
        assert_eq!(
            req.url().as_str(),
            format!("{DEFAULT_BASE}/ilink/bot/sendmessage")
        );
        assert_eq!(req.headers()["AuthorizationType"], "ilink_bot_token");
        let v: Value = serde_json::from_slice(req.body().unwrap().as_bytes().unwrap()).unwrap();
        assert_eq!(v["msg"]["context_token"], "ctx");
        assert_eq!(v["base_info"]["channel_version"], "2.4.10");
    }
}
