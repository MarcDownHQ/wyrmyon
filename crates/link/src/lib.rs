use std::convert::Infallible;

use serde_json::{Value, json};
use wyrmyon_transport_iroh::{IrohInfo, IrohTransport, Role, TRANSPORT};
use wyrmyon_wormhole::{Config, Mood, Wormhole};

pub use wyrmyon_transport_iroh::{Channel, MAX_MESSAGE, Relays, Route};
pub use wyrmyon_wormhole::{Code, CodeError, PUBLIC_RELAY};

pub const IROH_MESSAGE: &str = "wyrmyon-iroh-v1";

#[derive(Debug, Clone)]
pub struct Settings {
    pub relay_url: String,
    pub appid: String,
    pub app: String,
    pub iroh_relays: Relays,
}

impl Settings {
    #[must_use]
    pub fn new(appid: &str, app: &str) -> Self {
        Self {
            relay_url: PUBLIC_RELAY.to_owned(),
            appid: appid.to_owned(),
            app: app.to_owned(),
            iroh_relays: Relays::Default,
        }
    }

    fn config(&self) -> Config {
        Config {
            relay_url: self.relay_url.clone(),
            appid: self.appid.clone(),
            app_versions: json!({"wyrmyon": {"transports": [TRANSPORT], "offers": [self.app]}}),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Wormhole(#[from] wyrmyon_wormhole::Error),
    #[error(transparent)]
    Iroh(#[from] wyrmyon_transport_iroh::Error),
    #[error("the other side is not running {0}")]
    OtherApp(String),
    #[error("the other side gave up: {0}")]
    Refused(String),
}

impl Error {
    fn mood(&self) -> Mood {
        match self {
            Self::Wormhole(e) => e.mood(),
            Self::Iroh(_) | Self::OtherApp(_) | Self::Refused(_) => Mood::Errory,
        }
    }
}

pub struct Host {
    settings: Settings,
    code: Code,
}

impl Host {
    #[must_use]
    pub fn new(settings: Settings, words: usize) -> Self {
        Self {
            settings,
            code: Code::reusable(words),
        }
    }

    /// A host on a code the app chose, such as one both apps derive from a
    /// secret they already share. Use a reusable code (a nameplate of 7 digits
    /// or more), which the server never hands to anyone else.
    #[must_use]
    pub fn with_code(settings: Settings, code: Code) -> Self {
        Self { settings, code }
    }

    #[must_use]
    pub fn code(&self) -> &Code {
        &self.code
    }

    pub async fn accept(&self) -> Result<Channel, Error> {
        let Ok(channel) = link(
            &self.settings,
            self.code.clone(),
            Role::Sender,
            std::future::pending::<Infallible>(),
        )
        .await?;
        Ok(channel)
    }

    /// `accept`, given up if `cancel` finishes before a follower comes: the
    /// code is released on the mailbox and the result is `None`.
    pub async fn accept_until(
        &self,
        cancel: impl Future<Output = ()>,
    ) -> Result<Option<Channel>, Error> {
        Ok(
            link(&self.settings, self.code.clone(), Role::Sender, cancel)
                .await?
                .ok(),
        )
    }
}

pub async fn join(settings: &Settings, code: Code) -> Result<Channel, Error> {
    let Ok(channel) = link(
        settings,
        code,
        Role::Receiver,
        std::future::pending::<Infallible>(),
    )
    .await?;
    Ok(channel)
}

/// `join`, given up if `cancel` finishes before the host comes: the code is
/// released on the mailbox and the result is `None`.
pub async fn join_until(
    settings: &Settings,
    code: Code,
    cancel: impl Future<Output = ()>,
) -> Result<Option<Channel>, Error> {
    Ok(link(settings, code, Role::Receiver, cancel).await?.ok())
}

/// Links, or gives up with what `cancel` finished with.
async fn link<T>(
    settings: &Settings,
    code: Code,
    role: Role,
    cancel: impl Future<Output = T>,
) -> Result<Result<Channel, T>, Error> {
    let pending = Box::pin(wyrmyon_wormhole::join(&settings.config(), code)).await?;
    let mut wormhole = match Box::pin(pending.pair_or(cancel)).await? {
        Ok(wormhole) => wormhole,
        Err(cancelled) => return Ok(Err(cancelled)),
    };
    let linked = Box::pin(connect(&mut wormhole, settings, role)).await;
    let mood = linked.as_ref().map_or_else(Error::mood, |_| Mood::Happy);
    wormhole.close(mood).await;
    linked.map(Ok)
}

async fn connect(
    wormhole: &mut Wormhole,
    settings: &Settings,
    role: Role,
) -> Result<Channel, Error> {
    if !offers(wormhole.their_app_versions(), &settings.app) {
        refuse(wormhole, &format!("this code is for {}", settings.app)).await?;
        return Err(Error::OtherApp(settings.app.clone()));
    }
    let iroh = match IrohTransport::bind(role, settings.iroh_relays.clone()).await {
        Ok(iroh) => iroh,
        Err(e) => {
            refuse(wormhole, "cannot open an iroh endpoint").await?;
            return Err(e.into());
        }
    };
    let theirs = async {
        wormhole
            .send_json(&json!({ IROH_MESSAGE: iroh.info().await }))
            .await?;
        their_address(wormhole).await
    }
    .await;
    match theirs {
        Ok(theirs) => {
            let pipe = iroh.connect(&theirs, wormhole.key()).await?;
            Ok(pipe.into_channel().await?)
        }
        Err(e) => {
            iroh.close().await;
            Err(e)
        }
    }
}

fn offers(versions: &Value, app: &str) -> bool {
    let wyrmyon = &versions["wyrmyon"];
    let has = |key: &str, wanted: &str| {
        wyrmyon[key]
            .as_array()
            .is_some_and(|list| list.iter().any(|v| v == wanted))
    };
    has("transports", TRANSPORT) && has("offers", app)
}

async fn refuse(wormhole: &mut Wormhole, why: &str) -> Result<(), Error> {
    Ok(wormhole.send_json(&json!({ "error": why })).await?)
}

async fn their_address(wormhole: &mut Wormhole) -> Result<IrohInfo, Error> {
    loop {
        let message = wormhole.receive_json().await?;
        if let Some(why) = message.get("error") {
            return Err(Error::Refused(
                why.as_str().unwrap_or("no reason given").to_owned(),
            ));
        }
        if let Some(info) = message.get(IROH_MESSAGE) {
            return serde_json::from_value(info.clone()).map_err(|_| {
                Error::Wormhole(wyrmyon_wormhole::Error::Protocol(
                    "the other side's iroh address is malformed".into(),
                ))
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_peer_counts_only_when_it_speaks_iroh_and_offers_the_same_app() {
        let both = json!({"wyrmyon": {"transports": ["iroh-v1"], "offers": ["sync-v1"]}});
        assert!(offers(&both, "sync-v1"));
        assert!(!offers(&both, "other-v1"));
        let no_iroh = json!({"wyrmyon": {"transports": [], "offers": ["sync-v1"]}});
        assert!(!offers(&no_iroh, "sync-v1"));
        assert!(!offers(&json!({}), "sync-v1"));
    }

    #[test]
    fn settings_default_to_the_public_servers_and_advertise_the_app() {
        let settings = Settings::new("example.org/app", "sync-v1");
        assert_eq!(settings.relay_url, PUBLIC_RELAY);
        assert_eq!(settings.iroh_relays, Relays::Default);
        let config = settings.config();
        assert_eq!(config.appid, "example.org/app");
        assert!(offers(&config.app_versions, "sync-v1"));
    }
}
