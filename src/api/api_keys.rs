//! `/api-keys`: the temporary tokens.

use super::IsoDateTime;
use crate::Client;
use anyhow::Result;

secret! {
    /// A token that opens a single WebSocket, within seconds of its creation.
    TempToken;
}

/// A token to open a single WebSocket with.
#[derive(Debug, Clone, PartialEq, bon::Builder, serde::Deserialize)]
pub struct TempTokenResponse {
    #[builder(into)]
    pub token: TempToken,
    #[builder(into)]
    pub expires_at: IsoDateTime,
}

/// Temporary tokens.
impl Client {
    /// Generates a token to open a single WebSocket with, within 5 seconds.
    ///
    /// Give it to an application that must not hold your API key, such as one that runs on
    /// the device of a user. A browser sends it in the `token` parameter of the URL.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use gradium::{Client, Location, api::TtsSetup};
    ///
    /// # async fn example() -> anyhow::Result<()> {
    /// // On your server.
    /// let temporary = Client::from_env(None, None)?.generate_temp_token().await?;
    ///
    /// // On the device.
    /// let client = Client::from_location(temporary.token, Location::Default);
    /// let setup = TtsSetup::builder().voice_id("Bla6SbVMczYnOhfK").build();
    /// let result = client.tts(setup, "Hello, world!").await?;
    /// # Ok(())
    /// # }
    /// ```
    pub async fn generate_temp_token(&self) -> Result<TempTokenResponse> {
        self.get("api-keys/token", &()).await
    }
}
