//! Activation token state belongs to the platform opening our windows.
#[cfg(not(feature = "gpui-fast"))]
pub(crate) use gpui_platform_linux::{request_launch_activation_token, set_pending_activation_token};
#[cfg(feature = "gpui-fast")]
pub(crate) use linx_fast_linux::{request_launch_activation_token, set_pending_activation_token};
