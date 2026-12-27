//! Utility packages for common mobile operations.
//!
//! Each package is feature-gated and provides a shared API with
//! platform-specific implementations for iOS and Android.
//!
//! This embedded Android target uses only the Rust clipboard integration.
//! The other upstream packages depend on optional helper classes outside
//! the workbench. Do not expose those entry points on Android.

#[cfg(all(not(target_os = "android"), feature = "package_info"))]
pub mod package_info;

#[cfg(all(not(target_os = "android"), feature = "device_info"))]
pub mod device_info;

#[cfg(all(not(target_os = "android"), feature = "path_provider"))]
pub mod path_provider;

#[cfg(all(not(target_os = "android"), feature = "shared_preferences"))]
pub mod shared_preferences;

#[cfg(all(not(target_os = "android"), feature = "url_launcher"))]
pub mod url_launcher;

#[cfg(all(not(target_os = "android"), feature = "vibration"))]
pub mod vibration;

#[cfg(all(not(target_os = "android"), feature = "connectivity"))]
pub mod connectivity;

#[cfg(all(not(target_os = "android"), feature = "network_info"))]
pub mod network_info;

#[cfg(all(not(target_os = "android"), feature = "battery"))]
pub mod battery;

#[cfg(all(not(target_os = "android"), feature = "share"))]
pub mod share;

#[cfg(all(not(target_os = "android"), feature = "sensors"))]
pub mod sensors;

#[cfg(all(not(target_os = "android"), feature = "webview"))]
pub mod webview;

#[cfg(all(not(target_os = "android"), feature = "file_selector"))]
pub mod file_selector;

#[cfg(all(not(target_os = "android"), feature = "image_picker"))]
pub mod image_picker;

#[cfg(all(not(target_os = "android"), feature = "camera"))]
pub mod camera;

#[cfg(all(not(target_os = "android"), feature = "permission_handler"))]
pub mod permission_handler;

#[cfg(all(not(target_os = "android"), feature = "notifications"))]
pub mod notifications;

#[cfg(all(not(target_os = "android"), feature = "location"))]
pub mod location;

#[cfg(all(not(target_os = "android"), feature = "audio"))]
pub mod audio;

#[cfg(all(not(target_os = "android"), feature = "video_player"))]
pub mod video_player;

#[cfg(all(not(target_os = "android"), feature = "media_session"))]
pub mod media_session;

#[cfg(feature = "clipboard")]
pub mod clipboard;

#[cfg(all(not(target_os = "android"), feature = "in_app_review"))]
pub mod in_app_review;

#[cfg(all(not(target_os = "android"), feature = "local_auth"))]
pub mod local_auth;

#[cfg(all(not(target_os = "android"), feature = "contacts"))]
pub mod contacts;

#[cfg(all(not(target_os = "android"), feature = "calendar"))]
pub mod calendar;

#[cfg(all(not(target_os = "android"), feature = "maps_launcher"))]
pub mod maps_launcher;

#[cfg(all(not(target_os = "android"), feature = "maps"))]
pub mod maps;

#[cfg(all(not(target_os = "android"), feature = "deeplink"))]
pub mod deeplink;

#[cfg(all(not(target_os = "android"), feature = "microphone"))]
pub mod microphone;
