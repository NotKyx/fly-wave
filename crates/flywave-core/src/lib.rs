//! Core transport/client layer for the Rust Spotify engine.
//! Phase 0: token loading, spclient REST, pathfinder persisted GraphQL.

pub mod actions;
pub mod auth;
pub mod canvas;
pub mod catalog;
pub mod client;
pub mod crossfade;
pub mod discord;
pub mod dj;
pub mod error;
pub mod login;
pub mod lyrics;
pub mod mix;
pub mod old_audio;
pub mod pairing;
pub mod pathfinder;
pub mod podcast;
pub mod private;
pub mod quality;
pub mod release;
pub mod smart;
pub mod spclient;
pub mod user_data;
mod proto;

pub use auth::{AccessToken, AuthSession};
pub use login::{load_stored_session, save_stored_session, start_device_login, StoredSession};
pub use client::ApiClient;
pub use error::SpotifyError;
pub use pathfinder::Pathfinder;
pub use spclient::{SpClient};
