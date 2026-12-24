// Desktop spike (ADR 0024): opens a Tauri window on a microphone check page, to see whether getUserMedia
// and an AudioWorklet work in the system webview, and starts llama.cpp and Piper, to see that they build and
// link on every platform, before the real desktop app is built on top of them.

// no console window behind the app in release builds
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use tauri::Manager;

fn main() {
  check_llama();
  check_piper();
  tauri::Builder::default()
    .setup(|app| {
      let window = app.get_webview_window("main").expect("the main window from tauri.conf.json");
      allow_microphone(&window)?;
      Ok(())
    })
    .run(tauri::generate_context!())
    .expect("the Tauri app failed to run");
}

/// Starts the llama.cpp backend and prints which devices it found (CPU, Metal), so a run shows it linked.
fn check_llama() {
  match llama_cpp_2::llama_backend::LlamaBackend::init() {
    Ok(_backend) => {
      let devices: Vec<String> = llama_cpp_2::list_llama_ggml_backend_devices()
        .into_iter()
        .map(|device| format!("{} ({})", device.name, device.backend))
        .collect();
      println!("llama.cpp: ok, devices: {}", devices.join(", "));
    }
    Err(error) => eprintln!("llama.cpp: failed to start: {error}"),
  }
}

/// Path of a Piper voice (`<voice>.onnx`, with `<voice>.onnx.json` next to it) to synthesize a test sentence
/// with. espeak-ng finds its data through `PIPER_ESPEAKNG_DATA_DIRECTORY`, the working directory or the
/// executable's directory.
const PIPER_VOICE_ENV: &str = "MNEMOZYNE_PIPER_VOICE";
const PIPER_TEST_SENTENCE: &str = "Dzień dobry, zaczynamy grę.";

/// Synthesizes a test sentence with the voice from `MNEMOZYNE_PIPER_VOICE`, if set, and prints how much
/// audio came out; without the variable it only shows that Piper (onnxruntime, espeak-ng) linked.
fn check_piper() {
  let Some(voice) = std::env::var_os(PIPER_VOICE_ENV).map(std::path::PathBuf::from) else {
    println!("piper: linked; set {PIPER_VOICE_ENV} to a voice to synthesize a test sentence");
    return;
  };
  let spoken = load_piper(&voice).and_then(|mut piper| {
    piper.create(PIPER_TEST_SENTENCE, false, None, None, None, None).map_err(|error| error.to_string())
  });
  match spoken {
    Ok((samples, rate)) => {
      println!("piper: ok, {} samples at {rate} Hz ({:.1} s)", samples.len(), samples.len() as f32 / rate as f32)
    }
    Err(error) => eprintln!("piper: failed: {error}"),
  }
}

/// Loads a voice like `Piper::new`, but first drops the multi-character keys (diphthongs such as "aɪ") from
/// the config's phoneme map: current voices have them, piper-rs only accepts single characters, and it maps
/// espeak's output one character at a time, so it would never look those keys up anyway.
fn load_piper(voice: &std::path::Path) -> Result<piper_rs::Piper, String> {
  let mut config_path = voice.as_os_str().to_owned();
  config_path.push(".json");
  let text = std::fs::read_to_string(&config_path).map_err(|error| format!("reading the voice config: {error}"))?;
  let mut config: serde_json::Value =
    serde_json::from_str(&text).map_err(|error| format!("parsing the voice config: {error}"))?;
  if let Some(map) = config.get_mut("phoneme_id_map").and_then(serde_json::Value::as_object_mut) {
    map.retain(|phoneme, _| phoneme.chars().count() == 1);
  }
  let config: piper_rs::ModelConfig =
    serde_json::from_value(config).map_err(|error| format!("reading the voice config: {error}"))?;
  let session = ort::session::Session::builder()
    .and_then(|mut builder| builder.commit_from_file(voice))
    .map_err(|error| format!("loading the voice: {error}"))?;
  Ok(piper_rs::Piper::from_session(session, config))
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
