//! Public data models, endpoint configuration, and private serde DTOs for Roblox APIs.

use std::time::Duration;

use ram_core::PresenceState;
use serde::{Deserialize, Serialize};

/// Authenticated Roblox user identity returned by `GET /v1/users/authenticated`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthenticatedUser {
    pub id: u64,
    pub name: String,
    #[serde(rename = "displayName")]
    pub display_name: String,
}

/// Presence information for a single Roblox user returned by `POST /v1/presence/users`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserPresence {
    pub user_id: u64,
    pub presence: PresenceState,
    pub universe_id: Option<u64>,
    pub place_id: Option<u64>,
    pub root_place_id: Option<u64>,
    pub game_id: Option<String>,
    pub last_location: Option<String>,
}

/// Supported square headshot sizes for `GET /v1/users/avatar-headshot`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum HeadshotSize {
    Px48,
    Px60,
    Px100,
    #[default]
    Px150,
    Px180,
    Px420,
}

impl HeadshotSize {
    /// API query parameter representation required by `thumbnails.roblox.com`.
    pub const fn as_api_str(self) -> &'static str {
        match self {
            Self::Px48 => "48x48",
            Self::Px60 => "60x60",
            Self::Px100 => "100x100",
            Self::Px150 => "150x150",
            Self::Px180 => "180x180",
            Self::Px420 => "420x420",
        }
    }
}

/// Avatar headshot metadata returned by `GET /v1/users/avatar-headshot`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvatarHeadshot {
    pub target_id: u64,
    pub state: String,
    pub image_url: Option<String>,
}

/// Place/game metadata returned by `GET /v1/games/multiget-place-details`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaceDetails {
    pub place_id: u64,
    pub name: String,
    pub description: String,
    pub universe_id: u64,
    pub universe_root_place_id: Option<u64>,
    pub is_playable: bool,
    pub builder: Option<String>,
    pub builder_id: Option<u64>,
    pub url: Option<String>,
}

/// Base URLs for Roblox web APIs. Override only for offline mock testing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RobloxEndpoints {
    pub users_base: String,
    pub auth_base: String,
    pub presence_base: String,
    pub thumbnails_base: String,
    pub games_base: String,
}

impl RobloxEndpoints {
    /// Official production Roblox HTTPS API origins.
    pub fn production() -> Self {
        Self {
            users_base: "https://users.roblox.com".to_owned(),
            auth_base: "https://auth.roblox.com".to_owned(),
            presence_base: "https://presence.roblox.com".to_owned(),
            thumbnails_base: "https://thumbnails.roblox.com".to_owned(),
            games_base: "https://games.roblox.com".to_owned(),
        }
    }

    /// Point all API services at a single base URL (intended for offline `wiremock` tests).
    pub fn with_base_url(base_url: impl Into<String>) -> Self {
        let base = base_url.into().trim_end_matches('/').to_owned();
        Self {
            users_base: base.clone(),
            auth_base: base.clone(),
            presence_base: base.clone(),
            thumbnails_base: base.clone(),
            games_base: base,
        }
    }

    pub(crate) fn iter(&self) -> [&str; 5] {
        [
            &self.users_base,
            &self.auth_base,
            &self.presence_base,
            &self.thumbnails_base,
            &self.games_base,
        ]
    }
}

impl Default for RobloxEndpoints {
    fn default() -> Self {
        Self::production()
    }
}

/// Configuration for [`crate::RobloxClient`].
#[derive(Debug, Clone)]
pub struct ClientConfig {
    pub endpoints: RobloxEndpoints,
    pub timeout: Duration,
    pub connect_timeout: Duration,
    pub max_rate_limit_retries: usize,
    pub base_backoff: Duration,
    pub max_backoff: Duration,
    pub user_agent: String,
    /// Allow plain `http://` endpoints only when targeting loopback addresses (e.g. `wiremock`).
    pub allow_loopback_http: bool,
}

impl ClientConfig {
    /// Construct a loopback HTTP test configuration targeting a single mock server base URL.
    pub fn for_mock(base_url: impl Into<String>) -> Self {
        Self {
            endpoints: RobloxEndpoints::with_base_url(base_url),
            timeout: Duration::from_secs(5),
            connect_timeout: Duration::from_secs(5),
            max_rate_limit_retries: 3,
            base_backoff: Duration::from_millis(10),
            max_backoff: Duration::from_millis(200),
            user_agent: "RobloxAccountManager-Test/0.1".to_owned(),
            allow_loopback_http: true,
        }
    }
}

impl Default for ClientConfig {
    fn default() -> Self {
        Self {
            endpoints: RobloxEndpoints::production(),
            timeout: Duration::from_secs(20),
            connect_timeout: Duration::from_secs(10),
            max_rate_limit_retries: 3,
            base_backoff: Duration::from_millis(500),
            max_backoff: Duration::from_secs(10),
            user_agent: concat!("RobloxAccountManager/", env!("CARGO_PKG_VERSION")).to_owned(),
            allow_loopback_http: false,
        }
    }
}

// --- Internal wire DTOs ---

#[derive(Debug, Serialize)]
pub(crate) struct PresenceRequest<'a> {
    #[serde(rename = "userIds")]
    pub(crate) user_ids: &'a [u64],
}

#[derive(Debug, Deserialize)]
pub(crate) struct PresenceResponseDto {
    #[serde(rename = "userPresences")]
    pub(crate) user_presences: Vec<UserPresenceDto>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct UserPresenceDto {
    #[serde(rename = "userPresenceType")]
    pub(crate) user_presence_type: i32,
    #[serde(rename = "userId")]
    pub(crate) user_id: u64,
    #[serde(rename = "lastLocation")]
    pub(crate) last_location: Option<String>,
    #[serde(rename = "placeId")]
    pub(crate) place_id: Option<u64>,
    #[serde(rename = "rootPlaceId")]
    pub(crate) root_place_id: Option<u64>,
    #[serde(rename = "gameId")]
    pub(crate) game_id: Option<String>,
    #[serde(rename = "universeId")]
    pub(crate) universe_id: Option<u64>,
}

impl From<UserPresenceDto> for UserPresence {
    fn from(dto: UserPresenceDto) -> Self {
        let presence = match dto.user_presence_type {
            0 => PresenceState::Offline,
            1 => PresenceState::Online,
            2 => PresenceState::InGame {
                place_id: dto.place_id,
                root_place_id: dto.root_place_id,
                job_id: dto.game_id.clone(),
                last_location: dto.last_location.clone(),
            },
            3 => PresenceState::InStudio {
                last_location: dto.last_location.clone(),
            },
            4 => PresenceState::Invisible,
            _ => PresenceState::Unknown,
        };
        Self {
            user_id: dto.user_id,
            presence,
            universe_id: dto.universe_id,
            place_id: dto.place_id,
            root_place_id: dto.root_place_id,
            game_id: dto.game_id,
            last_location: dto.last_location,
        }
    }
}

#[derive(Debug, Deserialize)]
pub(crate) struct ThumbnailResponseDto {
    pub(crate) data: Vec<ThumbnailDto>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct ThumbnailDto {
    #[serde(rename = "targetId")]
    pub(crate) target_id: u64,
    pub(crate) state: String,
    #[serde(rename = "imageUrl")]
    pub(crate) image_url: Option<String>,
}

impl From<ThumbnailDto> for AvatarHeadshot {
    fn from(dto: ThumbnailDto) -> Self {
        Self {
            target_id: dto.target_id,
            state: dto.state,
            image_url: dto.image_url,
        }
    }
}

#[derive(Debug, Deserialize)]
pub(crate) struct PlaceDetailsDto {
    #[serde(rename = "placeId")]
    pub(crate) place_id: u64,
    pub(crate) name: String,
    #[serde(default)]
    pub(crate) description: String,
    #[serde(rename = "universeId")]
    pub(crate) universe_id: u64,
    #[serde(rename = "universeRootPlaceId")]
    pub(crate) universe_root_place_id: Option<u64>,
    #[serde(rename = "isPlayable", default)]
    pub(crate) is_playable: bool,
    pub(crate) builder: Option<String>,
    #[serde(rename = "builderId")]
    pub(crate) builder_id: Option<u64>,
    pub(crate) url: Option<String>,
}

impl From<PlaceDetailsDto> for PlaceDetails {
    fn from(dto: PlaceDetailsDto) -> Self {
        Self {
            place_id: dto.place_id,
            name: dto.name,
            description: dto.description,
            universe_id: dto.universe_id,
            universe_root_place_id: dto.universe_root_place_id,
            is_playable: dto.is_playable,
            builder: dto.builder,
            builder_id: dto.builder_id,
            url: dto.url,
        }
    }
}

/// Public Roblox game server summary returned by `GET /v1/games/{placeId}/servers/Public`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicServer {
    pub id: String,
    pub playing: u32,
    pub max_players: u32,
}

#[derive(Debug, Deserialize)]
pub(crate) struct PublicServersResponseDto {
    #[serde(default)]
    pub(crate) data: Vec<PublicServerDto>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct PublicServerDto {
    pub(crate) id: String,
    #[serde(default)]
    pub(crate) playing: u32,
    #[serde(rename = "maxPlayers", default)]
    pub(crate) max_players: u32,
}

impl From<PublicServerDto> for PublicServer {
    fn from(dto: PublicServerDto) -> Self {
        Self {
            id: dto.id,
            playing: dto.playing,
            max_players: dto.max_players,
        }
    }
}
