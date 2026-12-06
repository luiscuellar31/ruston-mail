//! Associate native dialogs on the UI thread; the shell retains the root window.

use std::sync::Arc;

use rfd::AsyncFileDialog;
use winit::window::Window;

/// The window a dialog belongs to.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum DialogOwner {
    /// The main window.
    Root,
    /// The window that has the focus, such as the composer's own, where the
    /// system can tell; the main window elsewhere.
    ActiveWindow,
}

pub(super) fn open<T>(
    root: Option<&Arc<Window>>,
    owner: DialogOwner,
    start: impl FnOnce(AsyncFileDialog) -> T,
) -> T {
    // Configure and start together while the native owner is retained. rfd
    // copies handles and macOS creates its panel synchronously on this thread.
    let dialog = AsyncFileDialog::new();
    if owner == DialogOwner::ActiveWindow
        && let Some(parent) = active::Parent::new()
    {
        return start(dialog.set_parent(&parent));
    }
    let dialog = match root {
        Some(window) => dialog.set_parent(window.as_ref()),
        None => dialog,
    };
    start(dialog)
}

#[cfg(target_os = "macos")]
mod active {
    use objc2::{MainThreadMarker, rc::Retained};
    use objc2_app_kit::{NSApplication, NSView, NSWindow};
    use std::ptr::NonNull;
    use winit::raw_window_handle::{
        AppKitDisplayHandle, AppKitWindowHandle, DisplayHandle, HandleError, HasDisplayHandle,
        HasWindowHandle, WindowHandle,
    };

    pub(super) struct Parent {
        // Retain both objects while rfd copies the handle and creates its panel.
        _window: Retained<NSWindow>,
        view: Retained<NSView>,
    }

    impl Parent {
        pub(super) fn new() -> Option<Self> {
            let marker = MainThreadMarker::new()?;
            let window = NSApplication::sharedApplication(marker).keyWindow()?;
            let view = window.contentView()?;
            Some(Self {
                _window: window,
                view,
            })
        }
    }

    impl HasWindowHandle for Parent {
        fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
            let view = NonNull::from(&*self.view).cast();
            // SAFETY: the retained view belongs to a retained window, and the
            // returned handle borrows this main-thread-only owner.
            Ok(unsafe { WindowHandle::borrow_raw(AppKitWindowHandle::new(view).into()) })
        }
    }

    impl HasDisplayHandle for Parent {
        fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
            // SAFETY: AppKit display handles contain no borrowed pointers.
            Ok(unsafe { DisplayHandle::borrow_raw(AppKitDisplayHandle::new().into()) })
        }
    }
}

#[cfg(target_os = "windows")]
mod active {
    use std::num::NonZeroIsize;
    use winit::raw_window_handle::{
        DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, Win32WindowHandle,
        WindowHandle, WindowsDisplayHandle,
    };

    pub(super) struct Parent(NonZeroIsize);

    impl Parent {
        pub(super) fn new() -> Option<Self> {
            // SAFETY: this only queries the window active on the UI thread.
            NonZeroIsize::new(unsafe {
                windows_sys::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow()
            } as isize)
            .map(Self)
        }
    }

    impl HasWindowHandle for Parent {
        fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
            // SAFETY: the borrow lasts while `open` runs on the UI thread, where
            // the window cannot close meanwhile. rfd copies the HWND as the
            // dialog's owner and calls `Show` with it from a thread of its own
            // for as long as the dialog is open, while the composer's window
            // can close, as an expiring session closes it. An HWND is a handle
            // Windows checks at each call, not memory: closing the owner
            // closes the dialog with it, rfd reports it as cancelled, and the
            // files of a draft that closed are not taken.
            Ok(unsafe { WindowHandle::borrow_raw(Win32WindowHandle::new(self.0).into()) })
        }
    }

    impl HasDisplayHandle for Parent {
        fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
            // SAFETY: Windows display handles contain no borrowed pointers.
            Ok(unsafe { DisplayHandle::borrow_raw(WindowsDisplayHandle::new().into()) })
        }
    }
}

/// No window but the main one: eframe exposes only the root's native handle
/// for its immediate child viewports, so there is never another parent.
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
mod active {
    use winit::raw_window_handle::{
        DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, WindowHandle,
    };

    pub(super) enum Parent {}

    impl Parent {
        pub(super) fn new() -> Option<Self> {
            None
        }
    }

    impl HasWindowHandle for Parent {
        fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
            match *self {}
        }
    }

    impl HasDisplayHandle for Parent {
        fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
            match *self {}
        }
    }
}
