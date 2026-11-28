//! Clocks that work in the browser: `std::time` types on native targets, `web-time`'s on wasm32
//! (where `std::time::Instant::now()` panics).

pub use web_time::{Duration, Instant, SystemTime, UNIX_EPOCH};
