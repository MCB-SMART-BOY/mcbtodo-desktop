//! GPUI's first-open gate and document-transfer protocol. All policy is Rust.
//! Android owns the picker and dialogs. A result never opens a workspace or
//! selects a destination unless it matches a request made by this activity.

#[cfg(target_os = "android")]
mod android;
pub mod policy;
#[cfg(target_os = "android")]
pub use android::{
    Session, WriteDocument, backup, choose_document, failed_start, pick_files, register,
    startup_error,
};
