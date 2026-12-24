// Desktop spike (ADR 0024): opens a Tauri window on a microphone check page, to see whether getUserMedia
// and an AudioWorklet work in the system webview before the real desktop app is built on top of it.

// no console window behind the app in release builds
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use tauri::Manager;

fn main() {
  tauri::Builder::default()
    .setup(|app| {
      let window = app.get_webview_window("main").expect("the main window from tauri.conf.json");
      allow_microphone(&window)?;
      Ok(())
    })
    .run(tauri::generate_context!())
    .expect("the Tauri app failed to run");
}

/// WebKitGTK has media streams off and rejects permission requests nobody handles, so turn them on
/// and grant microphone (user media) requests; other requests keep WebKit's default answer.
#[cfg(target_os = "linux")]
fn allow_microphone(window: &tauri::WebviewWindow) -> tauri::Result<()> {
  use webkit2gtk::{PermissionRequestExt, SettingsExt, UserMediaPermissionRequest, WebViewExt};
  use webkit2gtk::glib::object::ObjectExt;

  window.with_webview(|webview| {
    let view = webview.inner();
    if let Some(settings) = view.settings() {
      settings.set_enable_media_stream(true);
      settings.set_enable_webrtc(true);
    }
    view.connect_permission_request(|_, request| {
      if request.is::<UserMediaPermissionRequest>() {
        request.allow();
        return true;
      }
      false
    });
  })
}

/// WKWebView asks the user itself once Info.plist has NSMicrophoneUsageDescription.
#[cfg(not(target_os = "linux"))]
fn allow_microphone(_window: &tauri::WebviewWindow) -> tauri::Result<()> {
  Ok(())
}
