use std::sync::{
    Arc, Once,
    atomic::{AtomicBool, Ordering},
};

use block2::{DynBlock, RcBlock};
use eframe::egui;
use objc2::{
    AllocAnyThread, DefinedClass, define_class, msg_send,
    rc::Retained,
    runtime::{Bool, ProtocolObject},
};
use objc2_foundation::{NSArray, NSBundle, NSError, NSObject, NSObjectProtocol, NSString};
use objc2_user_notifications::{
    UNAuthorizationOptions, UNAuthorizationStatus, UNMutableNotificationContent,
    UNNotificationRequest, UNNotificationResponse, UNNotificationSettings, UNNotificationSound,
    UNUserNotificationCenter, UNUserNotificationCenterDelegate,
};

use super::{SharedStatus, Status};

/// The one identifier Ruston's notifications have, so each replaces the last.
const NEW_MAIL: &str = "ruston-new-mail";

/// Whether this is the packaged application, whose identity a notification
/// center needs: `currentNotificationCenter` can raise an Objective-C
/// exception for a bare executable, as tests run.
fn has_app_identity() -> bool {
    NSBundle::mainBundle()
        .bundleIdentifier()
        .is_some_and(|id| id.to_string() == crate::ui::identity::APP_ID)
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and the delegate
    // holds only an egui context, which any thread may use.
    #[unsafe(super = NSObject)]
    #[ivars = egui::Context]
    struct RustonNotificationDelegate;

    unsafe impl NSObjectProtocol for RustonNotificationDelegate {}

    unsafe impl UNUserNotificationCenterDelegate for RustonNotificationDelegate {
        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn clicked(
            &self,
            _center: &UNUserNotificationCenter,
            _response: &UNNotificationResponse,
            done: &DynBlock<dyn Fn()>,
        ) {
            bring_back(self.ivars());
            done.call(());
        }
    }
);

impl RustonNotificationDelegate {
    fn new(context: egui::Context) -> Retained<Self> {
        let delegate = Self::alloc().set_ivars(context);
        // SAFETY: NSObject's init, which the class inherits.
        unsafe { msg_send![super(delegate), init] }
    }
}

/// Lets a click on a notification reach Ruston: without a delegate, macOS
/// tells the app nothing of it, and a minimized window stays in the Dock.
/// The center holds its delegate weakly, so this one stays for the process.
fn hear_clicks(context: egui::Context) {
    static HEARD: Once = Once::new();
    HEARD.call_once(|| {
        let delegate = RustonNotificationDelegate::new(context);
        UNUserNotificationCenter::currentNotificationCenter()
            .setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        let _ = Retained::into_raw(delegate);
    });
}

/// Restores and focuses the mailbox window, as a click on a Windows toast
/// does.
fn bring_back(context: &egui::Context) {
    context.send_viewport_cmd_to(
        egui::ViewportId::ROOT,
        egui::ViewportCommand::Minimized(false),
    );
    context.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Focus);
    context.request_repaint();
}

pub(super) fn request_permission(status: SharedStatus, context: egui::Context) {
    if !has_app_identity() {
        status.set(Status::Unavailable);
        return;
    }
    hear_clicks(context.clone());
    status.set(Status::Pending);
    let completion = RcBlock::new(move |granted: Bool, error: *mut NSError| {
        let result = if !error.is_null() {
            Status::Unavailable
        } else if granted.as_bool() {
            Status::Ready
        } else {
            Status::Denied
        };
        status.set(result);
        context.request_repaint();
    });
    UNUserNotificationCenter::currentNotificationCenter()
        .requestAuthorizationWithOptions_completionHandler(
            UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound,
            &completion,
        );
}

pub(super) fn show(
    sender: &str,
    subject: &str,
    enabled: Arc<AtomicBool>,
    status: SharedStatus,
    context: egui::Context,
) {
    if !has_app_identity() {
        return;
    }
    let sender = sender.to_owned();
    let subject = subject.to_owned();
    // Read current authorization for each arrival so permission changes in
    // System Settings take effect without asking again or restarting the app.
    let settings = RcBlock::new(move |settings: std::ptr::NonNull<UNNotificationSettings>| {
        if !enabled.load(Ordering::Acquire) {
            return;
        }
        // SAFETY: Apple's completion block provides a valid settings object for
        // the duration of this callback. No reference escapes it.
        let authorization = unsafe { settings.as_ref() }.authorizationStatus();
        if authorization != UNAuthorizationStatus::Authorized
            && authorization != UNAuthorizationStatus::Provisional
        {
            status.set(Status::Denied);
            context.request_repaint();
            return;
        }
        status.set(Status::Ready);
        context.request_repaint();
        deliver(
            &sender,
            &subject,
            enabled.clone(),
            status.clone(),
            context.clone(),
        );
    });
    UNUserNotificationCenter::currentNotificationCenter()
        .getNotificationSettingsWithCompletionHandler(&settings);
}

/// Takes what Ruston delivered away from the screen and Notification Center.
pub(super) fn clear() {
    if has_app_identity() {
        UNUserNotificationCenter::currentNotificationCenter().removeAllDeliveredNotifications();
    }
}

fn deliver(
    sender: &str,
    subject: &str,
    enabled: Arc<AtomicBool>,
    status: SharedStatus,
    context: egui::Context,
) {
    let content = UNMutableNotificationContent::new();
    content.setTitle(&NSString::from_str(sender));
    content.setBody(&NSString::from_str(subject));
    content.setSound(Some(&UNNotificationSound::defaultSound()));
    let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
        &NSString::from_str(NEW_MAIL),
        &content,
        None,
    );
    let completion = RcBlock::new(move |error: *mut NSError| {
        if !error.is_null() {
            status.set(Status::Unavailable);
            context.request_repaint();
        } else if !enabled.load(Ordering::Acquire) {
            // Turned off as it went out, after `clear` had run: taken away
            // again, since its account is gone.
            take_back();
        }
    });
    UNUserNotificationCenter::currentNotificationCenter()
        .addNotificationRequest_withCompletionHandler(&request, Some(&completion));
}

/// Takes Ruston's notification away, delivered or about to be.
fn take_back() {
    let center = UNUserNotificationCenter::currentNotificationCenter();
    let identifiers = NSArray::from_retained_slice(&[NSString::from_str(NEW_MAIL)]);
    center.removePendingNotificationRequestsWithIdentifiers(&identifiers);
    center.removeDeliveredNotificationsWithIdentifiers(&identifiers);
}

#[cfg(test)]
mod tests {
    use objc2::sel;

    use super::*;

    #[test]
    fn a_click_on_a_notification_brings_the_window_back() {
        let context = egui::Context::default();
        let delegate = RustonNotificationDelegate::new(context.clone());
        // macOS looks for this selector, and without it tells no one.
        assert!(delegate.respondsToSelector(sel!(
            userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:
        )));
        let mut output = context.run_ui(egui::RawInput::default(), |ui| bring_back(ui.ctx()));
        let root = output
            .viewport_output
            .remove(&egui::ViewportId::ROOT)
            .unwrap();
        output.drop_without_applying_deltas();
        // egui adds its own commands to a first frame after these.
        assert!(root.commands.starts_with(&[
            egui::ViewportCommand::Minimized(false),
            egui::ViewportCommand::Focus
        ]));
    }
}
