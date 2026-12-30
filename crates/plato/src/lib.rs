pub mod app;
mod cache_invalidation;
pub mod platform;
#[cfg(all(target_arch = "arm", target_env = "musl"))]
mod kindle;
#[cfg(any(test, all(target_arch = "arm", target_env = "musl")))]
mod voyage_sleep;
#[cfg(any(test, all(target_arch = "arm", target_env = "musl")))]
mod voyage_usb;

#[cfg(all(target_arch = "arm", target_env = "musl"))]
pub use kindle::screen_command;
