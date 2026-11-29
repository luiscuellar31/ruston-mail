use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use zbus::object_server::SignalEmitter;

use super::*;

type Held = Arc<Mutex<HashMap<(&'static str, &'static str), OwnedValue>>>;

/// A settings portal that tells the settings it holds; one of `version` 1
/// has no `ReadOne`.
struct Portal {
    held: Held,
    version: u32,
}

impl Portal {
    fn value(&self, namespace: &str, key: &str) -> zbus::fdo::Result<OwnedValue> {
        let held = self.held.lock().unwrap();
        held.iter()
            .find(|(name, _)| **name == (namespace, key))
            .and_then(|(_, value)| value.try_clone().ok())
            .ok_or_else(|| zbus::fdo::Error::Failed("no such setting".into()))
    }
}

#[zbus::interface(name = "org.freedesktop.portal.Settings")]
impl Portal {
    fn read_one(&self, namespace: &str, key: &str) -> zbus::fdo::Result<OwnedValue> {
        if self.version < 2 {
            return Err(zbus::fdo::Error::UnknownMethod("ReadOne".into()));
        }
        self.value(namespace, key)
    }

    /// As the portal's first version did: the value inside a second variant.
    fn read(&self, namespace: &str, key: &str) -> zbus::fdo::Result<OwnedValue> {
        let value = self.value(namespace, key)?;
        OwnedValue::try_from(Value::Value(Box::new(value.into())))
            .map_err(|error| zbus::fdo::Error::Failed(error.to_string()))
    }

    #[zbus(signal)]
    async fn setting_changed(
        emitter: &SignalEmitter<'_>,
        namespace: &str,
        key: &str,
        value: Value<'_>,
    ) -> zbus::Result<()>;
}

/// A connection to a portal of `version` that holds `settings`, with the
/// portal's own end and what it holds.
async fn portal(
    version: u32,
    settings: &[((&'static str, &'static str), Value<'static>)],
) -> (zbus::Connection, zbus::Connection, Held) {
    let held: Held = Arc::new(Mutex::new(
        settings
            .iter()
            .map(|(name, value)| (*name, OwnedValue::try_from(value.clone()).unwrap()))
            .collect(),
    ));
    let (client, server) = zbus::connection::socket::Channel::pair();
    let guid = zbus::Guid::generate();
    let server = zbus::connection::Builder::authenticated_socket(server, guid.clone())
        .unwrap()
        .p2p()
        .serve_at(
            PATH,
            Portal {
                held: held.clone(),
                version,
            },
        )
        .unwrap()
        .build();
    let client = zbus::connection::Builder::authenticated_socket(client, guid)
        .unwrap()
        .p2p()
        .build();
    let (server, client) = tokio::try_join!(server, client).unwrap();
    (client, server, held)
}

#[tokio::test]
async fn the_portal_s_setting_decides_and_gnome_s_stands_in_for_it() {
    let (reduce, animate) = (Value::U32(1), Value::Bool(true));
    for (version, settings, asked) in [
        (2, vec![], false),
        (2, vec![(REDUCED_MOTION, reduce.clone())], true),
        (2, vec![(REDUCED_MOTION, Value::U32(0))], false),
        // A value from a later version of the portal is no preference.
        (2, vec![(REDUCED_MOTION, Value::U32(7))], false),
        // The portal's own setting, when it has one, is the one that counts.
        (
            2,
            vec![
                (REDUCED_MOTION, Value::U32(0)),
                (ANIMATIONS, Value::Bool(false)),
            ],
            false,
        ),
        (2, vec![(ANIMATIONS, Value::Bool(false))], true),
        (2, vec![(ANIMATIONS, animate.clone())], false),
        // The first version of the portal wraps what it reads twice.
        (1, vec![(ANIMATIONS, Value::Bool(false))], true),
        (1, vec![(REDUCED_MOTION, reduce.clone())], true),
        (1, vec![(ANIMATIONS, animate.clone())], false),
    ] {
        let (client, _server, _) = portal(version, &settings).await;
        let proxy = zbus::Proxy::new(&client, PORTAL, PATH, SETTINGS)
            .await
            .unwrap();
        assert_eq!(
            motion_reduced(&proxy).await,
            asked,
            "version {version}: {settings:?}"
        );
    }
}

#[test]
fn a_color_scheme_prefers_dark_light_or_neither() {
    assert_eq!(preferred(0), None);
    assert_eq!(preferred(1), Some(Appearance::Dark));
    assert_eq!(preferred(2), Some(Appearance::Light));
    // A value from a later version of the portal is no preference.
    assert_eq!(preferred(3), None);
}

#[tokio::test]
async fn the_color_scheme_is_read_as_the_portal_has_it() {
    for (version, settings, scheme) in [
        (2, vec![], 0),
        (2, vec![(COLOR_SCHEME, Value::U32(1))], 1),
        (2, vec![(COLOR_SCHEME, Value::U32(2))], 2),
        // Of another type, it is none.
        (2, vec![(COLOR_SCHEME, Value::Bool(true))], 0),
        // The first version of the portal wraps what it reads twice.
        (1, vec![(COLOR_SCHEME, Value::U32(2))], 2),
    ] {
        let (client, _server, _) = portal(version, &settings).await;
        let proxy = zbus::Proxy::new(&client, PORTAL, PATH, SETTINGS)
            .await
            .unwrap();
        assert_eq!(
            color_scheme_set(&proxy).await,
            scheme,
            "version {version}: {settings:?}"
        );
    }
}

#[tokio::test]
async fn changes_of_the_settings_are_followed_and_told() {
    let (client, server, held) = portal(
        2,
        &[
            (REDUCED_MOTION, Value::U32(0)),
            (COLOR_SCHEME, Value::U32(1)),
        ],
    )
    .await;
    let told = Arc::new(Told::default());
    let times_told = Arc::new(AtomicU32::new(0));
    let following = {
        let (told, times_told) = (told.clone(), times_told.clone());
        tokio::spawn(async move {
            follow(&client, &told, || {
                times_told.fetch_add(1, Ordering::Relaxed);
            })
            .await
        })
    };
    let portal = server
        .object_server()
        .interface::<_, Portal>(PATH)
        .await
        .unwrap();
    // The first reading is told too.
    let first = tokio::time::timeout(Duration::from_secs(5), async {
        while times_told.load(Ordering::Relaxed) == 0 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
    assert!(first.is_ok(), "the first reading was not told");
    assert_eq!(told.color_scheme.load(Ordering::Relaxed), 1);

    // A change of either is followed, and told.
    held.lock()
        .unwrap()
        .insert(REDUCED_MOTION, OwnedValue::from(1u32));
    let before = times_told.load(Ordering::Relaxed);
    let heard = change_until(&portal, REDUCED_MOTION, 1, || {
        told.reduced_motion.load(Ordering::Relaxed) && times_told.load(Ordering::Relaxed) > before
    });
    assert!(heard.await, "the change of motion was not followed");
    held.lock()
        .unwrap()
        .insert(COLOR_SCHEME, OwnedValue::from(2u32));
    let before = times_told.load(Ordering::Relaxed);
    let heard = change_until(&portal, COLOR_SCHEME, 2, || {
        told.color_scheme.load(Ordering::Relaxed) == 2
            && times_told.load(Ordering::Relaxed) > before
    });
    assert!(heard.await, "the change of color scheme was not followed");
    following.abort();
}

/// Sends the portal's signal that `setting` is now `value` until `heard`
/// holds, which the follower makes so once it listens; whether it did
/// within five seconds.
async fn change_until(
    portal: &zbus::object_server::InterfaceRef<Portal>,
    (namespace, key): (&'static str, &'static str),
    value: u32,
    heard: impl Fn() -> bool,
) -> bool {
    tokio::time::timeout(Duration::from_secs(5), async {
        while !heard() {
            Portal::setting_changed(portal.signal_emitter(), namespace, key, Value::U32(value))
                .await
                .unwrap();
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .is_ok()
}
