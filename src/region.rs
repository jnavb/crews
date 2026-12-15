// Where the user's tenant is homed. Teams serves each region from its own middle tier, chat service
// and teams-and-channels service; the `regionGtms` object of the authsvc authz response names them
// (the same response that hands out the skype token). They're kept in memory and in the cache, so
// a run that reuses a cached skype token, and doesn't ask authz again, still knows them.

use crate::utils::{get_cache, save_to_cache};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::{LazyLock, RwLock};

const CACHE_FILE: &str = "region.json";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegionUrls {
    // Partitioned middle tier, e.g. https://teams.microsoft.com/api/mt/part/emea-02
    pub middle_tier: String,
    // Chat service behind the Teams front door, e.g. https://teams.microsoft.com/api/chatsvc/emea
    pub chat_service: String,
    // Teams and channels service, e.g. https://teams.microsoft.com/api/csa/emea
    pub teams_and_channels: String,
    // Unified presence, e.g. https://presence.teams.microsoft.com or https://teams.microsoft.com/ups/emea
    pub unified_presence: String,
}

impl Default for RegionUrls {
    // Used only until the authz response has been seen: the region Crews was written against
    fn default() -> Self {
        RegionUrls {
            unified_presence: "https://teams.microsoft.com/ups/emea".to_string(),
            ..RegionUrls::for_region("emea", "https://teams.microsoft.com/api/mt/part/emea-02")
        }
    }
}

impl RegionUrls {
    fn for_region(region: &str, middle_tier: &str) -> Self {
        RegionUrls {
            middle_tier: middle_tier.to_string(),
            chat_service: format!("https://teams.microsoft.com/api/chatsvc/{region}"),
            teams_and_channels: format!("https://teams.microsoft.com/api/csa/{region}"),
            // There's no /ups/<region> for every region (/ups/amer answers 405); the global host
            // serves them all
            unified_presence: GLOBAL_PRESENCE.to_string(),
        }
    }

    // Whether every URL points at the kind of service it's used for. A region.json written by an
    // older Crews may not: some tenants' authz names the middle tier as teamsAndChannelsService.
    fn is_usable(&self) -> bool {
        self.middle_tier.starts_with(MIDDLE_TIER)
            && self.chat_service.starts_with(CHAT_SERVICE)
            && self.teams_and_channels.starts_with(TEAMS_AND_CHANNELS)
            && is_presence_url(&self.unified_presence)
    }

    // Reads the `regionGtms` object of an authz response. None when it doesn't say which region the
    // tenant is in; any single URL it lacks (or that isn't a Teams one) is derived from the region.
    pub fn from_region_gtms(gtms: &Value) -> Option<Self> {
        let url = |key: &str| {
            gtms.get(key)
                .and_then(Value::as_str)
                .and_then(teams_url)
        };

        // Each URL is only taken if it points at the service it's used for. Some tenants' authz
        // names the partitioned middle tier (…/api/mt/part/amer-02) as teamsAndChannelsService,
        // where the chat list isn't (404); chatSvcAggAfd then names the chat service aggregator
        let chat_service = url("chatServiceAfd").filter(|url| url.starts_with(CHAT_SERVICE));
        let teams_and_channels = ["chatSvcAggAfd", "teamsAndChannelsService"]
            .into_iter()
            .filter_map(url)
            .find(|url| url.starts_with(TEAMS_AND_CHANNELS));
        let region = [&chat_service, &teams_and_channels]
            .into_iter()
            .flatten()
            .find_map(|url| region_name(last_segment(url)))
            .or_else(|| {
                // https://emea.ng.msg.teams.microsoft.com
                let chat_host = url("chatService")?;
                let host = url::Url::parse(&chat_host).ok()?.host_str()?.to_string();
                host.strip_suffix(".ng.msg.teams.microsoft.com")
                    .and_then(region_name)
            })?;

        // The partitioned one (…/api/mt/part/emea-02) is what Teams web calls for profiles,
        // pictures and settings; the plain middle tier (…/api/mt/emea) serves them too
        let middle_tier = ["userProfileService", "middleTier"]
            .into_iter()
            .filter_map(url)
            .find(|url| url.starts_with(MIDDLE_TIER))
            .unwrap_or_else(|| format!("https://teams.microsoft.com/api/mt/{region}"));

        let fallback = RegionUrls::for_region(&region, &middle_tier);
        Some(RegionUrls {
            middle_tier,
            chat_service: chat_service.unwrap_or(fallback.chat_service),
            teams_and_channels: teams_and_channels.unwrap_or(fallback.teams_and_channels),
            unified_presence: url("unifiedPresence")
                .filter(|url| is_presence_url(url))
                .unwrap_or(fallback.unified_presence),
        })
    }
}

const MIDDLE_TIER: &str = "https://teams.microsoft.com/api/mt/";
const CHAT_SERVICE: &str = "https://teams.microsoft.com/api/chatsvc/";
const TEAMS_AND_CHANNELS: &str = "https://teams.microsoft.com/api/csa/";
const GLOBAL_PRESENCE: &str = "https://presence.teams.microsoft.com";

fn is_presence_url(url: &str) -> bool {
    url == GLOBAL_PRESENCE || url.starts_with("https://teams.microsoft.com/ups/")
}

// The requests carry the user's tokens, so only Teams hosts are taken from the response
fn teams_url(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url).ok()?;
    let host = parsed.host_str()?;
    (parsed.scheme() == "https"
        && (host == "teams.microsoft.com" || host.ends_with(".teams.microsoft.com"))
        && parsed.query().is_none())
    .then(|| url.trim_end_matches('/').to_string())
}

fn last_segment(url: &str) -> &str {
    url.rsplit('/').next().unwrap_or_default()
}

// emea, amer, apac, … : it goes into URL paths, so nothing but letters, digits and dashes
fn region_name(name: &str) -> Option<String> {
    (!name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
        .then(|| name.to_string())
}

// A cached region.json that isn't usable is dropped, so authz is asked again (see main.rs)
static REGION: LazyLock<RwLock<Option<RegionUrls>>> =
    LazyLock::new(|| RwLock::new(get_cache::<RegionUrls>(CACHE_FILE).filter(RegionUrls::is_usable)));

// The tenant's URLs, or emea's while they aren't known yet
pub fn urls() -> RegionUrls {
    REGION.read().unwrap().clone().unwrap_or_default()
}

pub fn is_known() -> bool {
    REGION.read().unwrap().is_some()
}

// Called with the `regionGtms` of every authz response
pub fn remember(gtms: &Value) {
    let Some(urls) = RegionUrls::from_region_gtms(gtms) else {
        return;
    };
    let mut region = REGION.write().unwrap();
    if region.as_ref() != Some(&urls) {
        save_to_cache(CACHE_FILE, &urls);
        *region = Some(urls);
    }
}

// The thread id in a thread's URL, e.g. the Location of a newly created chat:
// https://amer.ng.msg.teams.microsoft.com/v1/threads/19:abc@thread.v2 or
// https://teams.microsoft.com/api/chatsvc/emea/v1/threads/19:abc@thread.v2
pub fn thread_id_from_link(link: &str) -> Option<&str> {
    let (_, id) = link.split_once("/threads/")?;
    let id = id.split(['/', '?', '#']).next()?;
    (!id.is_empty()).then_some(id)
}

// The MRI in a contact's URL, e.g.
// https://teams.microsoft.com/api/chatsvc/apac/v1/users/ME/contacts/8:orgid:<user id>
pub fn contact_from_link(link: &str) -> Option<&str> {
    let (_, contact) = link.split_once("/users/ME/contacts/")?;
    (!contact.is_empty()).then_some(contact)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_the_urls_of_the_tenants_region() {
        let authz = json!({
            "regionGtms": {
                "amsV2": "https://us-prod.asyncgw.teams.microsoft.com",
                "chatService": "https://amer.ng.msg.teams.microsoft.com",
                "chatServiceAfd": "https://teams.microsoft.com/api/chatsvc/amer",
                "middleTier": "https://teams.microsoft.com/api/mt/amer",
                "teamsAndChannelsService": "https://teams.microsoft.com/api/csa/amer",
                "unifiedPresence": "https://presence.teams.microsoft.com",
                "userProfileService": "https://teams.microsoft.com/api/mt/part/amer-03/",
            }
        });
        assert_eq!(
            RegionUrls::from_region_gtms(&authz["regionGtms"]),
            Some(RegionUrls {
                middle_tier: "https://teams.microsoft.com/api/mt/part/amer-03".to_string(),
                chat_service: "https://teams.microsoft.com/api/chatsvc/amer".to_string(),
                teams_and_channels: "https://teams.microsoft.com/api/csa/amer".to_string(),
                unified_presence: "https://presence.teams.microsoft.com".to_string(),
            })
        );
    }

    #[test]
    fn derives_what_the_response_lacks_from_the_region() {
        let authz = json!({
            "regionGtms": {
                "chatService": "https://apac.ng.msg.teams.microsoft.com",
                "middleTier": "https://teams.microsoft.com/api/mt/apac",
            }
        });
        assert_eq!(
            RegionUrls::from_region_gtms(&authz["regionGtms"]),
            Some(RegionUrls {
                middle_tier: "https://teams.microsoft.com/api/mt/apac".to_string(),
                chat_service: "https://teams.microsoft.com/api/chatsvc/apac".to_string(),
                teams_and_channels: "https://teams.microsoft.com/api/csa/apac".to_string(),
                unified_presence: "https://presence.teams.microsoft.com".to_string(),
            })
        );

        let only_chat = json!({"regionGtms": {"chatServiceAfd": "https://teams.microsoft.com/api/chatsvc/emea"}});
        assert_eq!(
            RegionUrls::from_region_gtms(&only_chat["regionGtms"]).map(|urls| urls.middle_tier),
            Some("https://teams.microsoft.com/api/mt/emea".to_string())
        );
    }

    #[test]
    fn takes_only_urls_of_the_right_service() {
        // What an amer tenant's authz said in December 2026: teamsAndChannelsService is the
        // middle tier, and the chat service aggregator is chatSvcAggAfd
        let authz = json!({
            "regionGtms": {
                "chatService": "https://amer.ng.msg.teams.microsoft.com",
                "chatServiceAfd": "https://teams.microsoft.com/api/chatsvc/amer",
                "chatSvcAggAfd": "https://teams.microsoft.com/api/csa/amer",
                "middleTier": "https://teams.microsoft.com/api/mt/part/amer-02",
                "teamsAndChannelsService": "https://teams.microsoft.com/api/mt/part/amer-02",
                "userProfileService": "https://teams.microsoft.com/api/userprofilesvc/amer",
                "unifiedPresence": "https://presence.teams.microsoft.com",
            }
        });
        assert_eq!(
            RegionUrls::from_region_gtms(&authz["regionGtms"]),
            Some(RegionUrls {
                middle_tier: "https://teams.microsoft.com/api/mt/part/amer-02".to_string(),
                chat_service: "https://teams.microsoft.com/api/chatsvc/amer".to_string(),
                teams_and_channels: "https://teams.microsoft.com/api/csa/amer".to_string(),
                unified_presence: "https://presence.teams.microsoft.com".to_string(),
            })
        );

        // Without chatSvcAggAfd, it's derived from the region instead of using the middle tier
        let mut gtms = authz["regionGtms"].clone();
        gtms.as_object_mut().unwrap().remove("chatSvcAggAfd");
        assert_eq!(
            RegionUrls::from_region_gtms(&gtms).map(|urls| urls.teams_and_channels),
            Some("https://teams.microsoft.com/api/csa/amer".to_string())
        );
    }

    #[test]
    fn drops_a_cached_region_from_older_versions() {
        let written_by_0_8_1 = RegionUrls {
            middle_tier: "https://teams.microsoft.com/api/mt/part/amer-02".to_string(),
            chat_service: "https://teams.microsoft.com/api/chatsvc/amer".to_string(),
            teams_and_channels: "https://teams.microsoft.com/api/mt/part/amer-02".to_string(),
            unified_presence: "https://teams.microsoft.com/ups/amer".to_string(),
        };
        assert!(!written_by_0_8_1.is_usable());
        assert!(RegionUrls::default().is_usable());
    }

    #[test]
    fn falls_back_to_emea_without_region_info() {
        assert_eq!(RegionUrls::from_region_gtms(&json!({})), None);
        assert_eq!(RegionUrls::from_region_gtms(&json!({"middleTier": "https://teams.microsoft.com/api/mt/"})), None);
        let defaults = RegionUrls::default();
        assert_eq!(defaults.middle_tier, "https://teams.microsoft.com/api/mt/part/emea-02");
        assert_eq!(defaults.chat_service, "https://teams.microsoft.com/api/chatsvc/emea");
        assert_eq!(defaults.teams_and_channels, "https://teams.microsoft.com/api/csa/emea");
        assert_eq!(defaults.unified_presence, "https://teams.microsoft.com/ups/emea");
    }

    #[test]
    fn ignores_hosts_that_arent_teams() {
        let authz = json!({
            "regionGtms": {
                "chatServiceAfd": "https://evil.example.com/api/chatsvc/amer",
                "teamsAndChannelsService": "http://teams.microsoft.com/api/csa/amer",
                "chatService": "https://amer.ng.msg.teams.microsoft.com.evil.example",
            }
        });
        assert_eq!(RegionUrls::from_region_gtms(&authz["regionGtms"]), None);

        let authz = json!({
            "regionGtms": {
                "chatServiceAfd": "https://teams.microsoft.com/api/chatsvc/emea",
                "userProfileService": "https://evil.example.com/api/mt/part/emea-02",
                "middleTier": "https://teams.microsoft.com/api/mt/emea",
            }
        });
        assert_eq!(
            RegionUrls::from_region_gtms(&authz["regionGtms"]).map(|urls| urls.middle_tier),
            Some("https://teams.microsoft.com/api/mt/emea".to_string())
        );
    }

    #[test]
    fn parses_thread_links_on_any_host() {
        assert_eq!(
            thread_id_from_link("https://emea.ng.msg.teams.microsoft.com/v1/threads/19:abc@thread.v2"),
            Some("19:abc@thread.v2")
        );
        assert_eq!(
            thread_id_from_link("https://amer.ng.msg.teams.microsoft.com/v1/threads/19:abc@thread.v2"),
            Some("19:abc@thread.v2")
        );
        assert_eq!(
            thread_id_from_link("https://teams.microsoft.com/api/chatsvc/apac/v1/threads/19:abc@thread.v2?view=x"),
            Some("19:abc@thread.v2")
        );
        assert_eq!(thread_id_from_link("https://emea.ng.msg.teams.microsoft.com/v1/threads/"), None);
        assert_eq!(thread_id_from_link("19:abc@thread.v2"), None);
    }

    #[test]
    fn parses_contact_links_on_any_host() {
        assert_eq!(
            contact_from_link("https://teams.microsoft.com/api/chatsvc/amer/v1/users/ME/contacts/8:orgid:abc"),
            Some("8:orgid:abc")
        );
        assert_eq!(
            contact_from_link("https://notifications.skype.net/v1/users/ME/contacts/8:orgid:abc"),
            Some("8:orgid:abc")
        );
        assert_eq!(contact_from_link("8:orgid:abc"), None);
    }
}
