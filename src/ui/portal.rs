//! What a Linux desktop's settings portal tells: whether it asks for less
//! motion, by `reduced-motion` where the portal has that key and otherwise
//! GNOME's `enable-animations`, which older portals pass on, and whether it
//! prefers a dark or a light look, by `color-scheme`.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use futures::StreamExt;
use zbus::zvariant::{OwnedValue, Value};

use crate::settings::Appearance;

const PORTAL: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";
const SETTINGS: &str = "org.freedesktop.portal.Settings";
/// The portal's own setting, a number: 1 asks for less motion.
const REDUCED_MOTION: (&str, &str) = ("org.freedesktop.appearance", "reduced-motion");
/// GNOME's, a boolean: off asks for less motion.
const ANIMATIONS: (&str, &str) = ("org.gnome.desktop.interface", "enable-animations");
/// A number: 1 prefers a dark look, 2 a light one, and 0 neither.
const COLOR_SCHEME: (&str, &str) = ("org.freedesktop.appearance", "color-scheme");

/// What the portal told last.
#[derive(Default)]
struct Told {
    reduced_motion: AtomicBool,
    /// As `color-scheme` has it.
    color_scheme: AtomicU32,
}

/// Whether the desktop asks for less motion: until the portal answers, and
/// where there is none, no.
#[cfg(target_os = "linux")]
pub(super) fn reduces_motion(context: &eframe::egui::Context) -> bool {
    told(context).reduced_motion.load(Ordering::Relaxed)
}

/// The look the desktop prefers; none where it prefers neither, or until
/// the portal answers, and where there is none.
#[cfg(target_os = "linux")]
pub(super) fn color_scheme(context: &eframe::egui::Context) -> Option<Appearance> {
    preferred(told(context).color_scheme.load(Ordering::Relaxed))
}

/// The look a `color-scheme` value prefers. A value a later version of the
/// portal adds is no preference.
fn preferred(color_scheme: u32) -> Option<Appearance> {
    match color_scheme {
        1 => Some(Appearance::Dark),
        2 => Some(Appearance::Light),
        _ => None,
    }
}

/// What the portal tells. The first call starts a thread that asks the
/// portal and then follows its changes, asking `context` for a pass after
/// each. Only that first call waits for the session bus, at most
/// `FIRST_ANSWER`, so the first frame already has the desktop's look.
#[cfg(target_os = "linux")]
fn told(context: &eframe::egui::Context) -> &'static Told {
    use std::sync::{Once, mpsc};
    use std::time::Duration;

    /// A running portal answers in milliseconds. Without a session bus the
    /// wait ends at once, and without a portal as soon as the bus says so.
    const FIRST_ANSWER: Duration = Duration::from_millis(100);

    static TOLD: Told = Told {
        reduced_motion: AtomicBool::new(false),
        color_scheme: AtomicU32::new(0),
    };
    static FOLLOWING: Once = Once::new();
    FOLLOWING.call_once(|| {
        let (answered, first_answer) = mpsc::channel();
        let context = context.clone();
        let followed = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map(|runtime| {
                std::thread::Builder::new()
                    .name("ruston-settings-portal".into())
                    .spawn(move || {
                        runtime.block_on(async move {
                            if let Ok(connection) = zbus::Connection::session().await {
                                let _ = follow(&connection, &TOLD, || {
                                    let _ = answered.send(());
                                    context.request_repaint();
                                })
                                .await;
                            }
                        });
                    })
            });
        // Without the thread nothing is asked, and the answers stay no.
        if matches!(followed, Ok(Ok(_))) {
            let _ = first_answer.recv_timeout(FIRST_ANSWER);
        }
    });
    &TOLD
}

/// Keeps `told` as the portal on `connection` has it, for as long as the
/// connection lasts, calling `changed` once it is first read and after each
/// change.
async fn follow(
    connection: &zbus::Connection,
    told: &Told,
    changed: impl Fn(),
) -> zbus::Result<()> {
    let settings = zbus::Proxy::new(connection, PORTAL, PATH, SETTINGS).await?;
    // Listening starts before the first reading, so no change falls between.
    let mut changes = settings.receive_signal("SettingChanged").await?;
    told.reduced_motion
        .store(motion_reduced(&settings).await, Ordering::Relaxed);
    told.color_scheme
        .store(color_scheme_set(&settings).await, Ordering::Relaxed);
    changed();
    while let Some(change) = changes.next().await {
        let body = change.body();
        let Ok((namespace, key, _)) = body.deserialize::<(&str, &str, Value<'_>)>() else {
            continue;
        };
        if [REDUCED_MOTION, ANIMATIONS].contains(&(namespace, key)) {
            told.reduced_motion
                .store(motion_reduced(&settings).await, Ordering::Relaxed);
        } else if (namespace, key) == COLOR_SCHEME {
            told.color_scheme
                .store(color_scheme_set(&settings).await, Ordering::Relaxed);
        } else {
            continue;
        }
        changed();
    }
    Ok(())
}

/// Whether the portal asks for less motion now: by its own setting when it
/// has one, and by GNOME's otherwise.
async fn motion_reduced(settings: &zbus::Proxy<'_>) -> bool {
    match setting(settings, REDUCED_MOTION).await {
        Some(Value::U32(preference)) => preference == 1,
        _ => matches!(
            setting(settings, ANIMATIONS).await,
            Some(Value::Bool(false))
        ),
    }
}

/// The portal's `color-scheme` now, 0 where it has none.
async fn color_scheme_set(settings: &zbus::Proxy<'_>) -> u32 {
    match setting(settings, COLOR_SCHEME).await {
        Some(Value::U32(color_scheme)) => color_scheme,
        _ => 0,
    }
}

/// One setting's value, or `None` when the portal has none by that name.
/// Portals before version 2 only have `Read`, which wraps the value twice.
async fn setting(
    settings: &zbus::Proxy<'_>,
    (namespace, key): (&str, &str),
) -> Option<Value<'static>> {
    let mut value: OwnedValue = match settings.call("ReadOne", &(namespace, key)).await {
        Ok(value) => value,
        Err(_) => settings.call("Read", &(namespace, key)).await.ok()?,
    };
    while let Value::Value(inner) = &*value {
        value = inner.try_to_owned().ok()?;
    }
    Some(value.into())
}

#[cfg(test)]
mod tests;
