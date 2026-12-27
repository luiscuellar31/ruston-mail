//! Which graphics API draws the windows. macOS draws with Metal and Windows
//! with DirectX 12, which wgpu also runs on WARP, Windows' software renderer,
//! where there is no GPU; OpenGL remains for a machine where that cannot
//! draw the window. Linux draws with OpenGL.

use crate::settings::Graphics;

/// Whether Settings offers a choice of graphics here.
pub(super) const HAS_CHOICE: bool = cfg!(any(target_os = "macos", target_os = "windows"));

/// Set to `opengl` to draw with OpenGL where another API is the usual one.
#[cfg(any(target_os = "macos", target_os = "windows"))]
const RENDERER_ENV: &str = "RUSTON_RENDERER";

/// The system's own graphics API, which wgpu draws with.
#[cfg(target_os = "macos")]
const NATIVE: (&str, wgpu::Backends) = ("Metal", wgpu::Backends::METAL);
#[cfg(target_os = "windows")]
const NATIVE: (&str, wgpu::Backends) = ("DirectX 12", wgpu::Backends::DX12);

/// The system's own API, unless Settings or `RUSTON_RENDERER=opengl` asks for
/// OpenGL.
#[cfg(any(target_os = "macos", target_os = "windows"))]
pub(super) fn preferred_renderer(graphics: Graphics) -> eframe::Renderer {
    if graphics == Graphics::OpenGl
        || std::env::var_os(RENDERER_ENV).is_some_and(|value| value == "opengl")
    {
        eframe::Renderer::Glow
    } else {
        eframe::Renderer::Wgpu
    }
}

/// OpenGL, the one renderer built here.
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub(super) fn preferred_renderer(_graphics: Graphics) -> eframe::Renderer {
    eframe::Renderer::Glow
}

/// The renderer to try when `result` says the first could not draw the
/// window, and why, to print: OpenGL after the system's own API failed, and
/// that API after OpenGL did, so a choice in Settings never keeps the app shut.
#[cfg(any(target_os = "macos", target_os = "windows"))]
pub(super) fn next_renderer(result: &eframe::Result) -> Option<(eframe::Renderer, String)> {
    match result {
        Err(eframe::Error::Wgpu(error)) => Some((
            eframe::Renderer::Glow,
            format!(
                "{} cannot draw the window ({error}); using OpenGL",
                NATIVE.0
            ),
        )),
        Err(
            error @ (eframe::Error::Glutin(_)
            | eframe::Error::NoGlutinConfigs(..)
            | eframe::Error::OpenGL(_)),
        ) => Some((
            eframe::Renderer::Wgpu,
            format!(
                "OpenGL cannot draw the window ({error}); using {}",
                NATIVE.0
            ),
        )),
        _ => None,
    }
}

/// OpenGL is the only renderer here, with none after it.
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub(super) fn next_renderer(_result: &eframe::Result) -> Option<(eframe::Renderer, String)> {
    None
}

/// The main window's options, drawn by `renderer`: with the set-up of the
/// system's own API.
#[cfg(any(target_os = "macos", target_os = "windows"))]
pub(super) fn native_options(
    viewport: eframe::egui::ViewportBuilder,
    renderer: eframe::Renderer,
    graphics: Graphics,
) -> eframe::NativeOptions {
    eframe::NativeOptions {
        viewport,
        renderer,
        wgpu_options: wgpu_options(graphics),
        ..Default::default()
    }
}

/// The main window's options, drawn by `renderer`.
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub(super) fn native_options(
    viewport: eframe::egui::ViewportBuilder,
    renderer: eframe::Renderer,
    _graphics: Graphics,
) -> eframe::NativeOptions {
    eframe::NativeOptions {
        viewport,
        renderer,
        ..Default::default()
    }
}

/// The system's own API on the GPU that uses the least power: the integrated
/// one on a laptop that also has a discrete GPU, which mail does not need
/// unless Settings asks for it. With no GPU at all, wgpu takes WARP on Windows.
#[cfg(any(target_os = "macos", target_os = "windows"))]
fn wgpu_options(graphics: Graphics) -> eframe::egui_wgpu::WgpuConfiguration {
    let mut setup = eframe::egui_wgpu::WgpuSetupCreateNew::without_display_handle();
    setup.instance_descriptor.backends = NATIVE.1;
    setup.power_preference = match graphics {
        Graphics::HighPerformance => wgpu::PowerPreference::HighPerformance,
        Graphics::Automatic | Graphics::OpenGl => wgpu::PowerPreference::LowPower,
    };
    eframe::egui_wgpu::WgpuConfiguration {
        wgpu_setup: setup.into(),
        ..Default::default()
    }
}
