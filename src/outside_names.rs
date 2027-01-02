//! The names of people in my chats who aren't in my organization's directory, like colleagues from
//! the group's other tenants (Settings › Organization). They're kept apart from the directory's
//! profiles by `is_short_profile`.

use std::collections::{HashMap, HashSet};

use crate::api::{Chat, Profile, ShortProfile};

pub const CACHE_FILE: &str = "outside_users.json";

/// The MRIs of chat members without a profile that weren't asked for yet.
pub fn missing(chats: &[Chat], users: &HashMap<String, Profile>, asked: &HashSet<String>) -> Vec<String> {
    let mut missing: Vec<_> = chats
        .iter()
        .flat_map(|chat| &chat.members)
        .filter(|member| member.mri.strip_prefix("8:orgid:").is_some_and(|id| !users.contains_key(id)))
        .filter(|member| !asked.contains(&member.mri))
        .map(|member| member.mri.clone())
        .collect();
    missing.sort();
    missing.dedup();
    missing
}

pub fn profile(short: ShortProfile) -> Option<Profile> {
    Some(Profile {
        id: short.mri.strip_prefix("8:orgid:")?.to_string(),
        display_name: Some(short.display_name.filter(|name| !name.trim().is_empty())?),
        given_name: short.given_name,
        surname: short.surname,
        job_title: short.job_title,
        company_name: short.company_name.or(short.tenant_name),
        mail: short.email,
        is_short_profile: Some(true),
        ..Default::default()
    })
}

pub fn is_outside(profile: &Profile) -> bool {
    profile.is_short_profile == Some(true)
}

/// Whether they're from another organization, guests in mine included.
pub fn is_from_elsewhere(profile: &Profile) -> bool {
    is_outside(profile) || profile.user_principal_name.as_deref().is_some_and(|name| name.contains("#EXT#"))
}

/// Adds the profiles the directory doesn't have.
pub fn add(users: &mut HashMap<String, Profile>, outside: impl IntoIterator<Item = Profile>) {
    for profile in outside {
        users.entry(profile.id.clone()).or_insert(profile);
    }
}

/// Forgets people I no longer share a chat with, as when their organization was removed.
pub fn forget_strangers(users: &mut HashMap<String, Profile>, chats: &[Chat]) {
    let members: HashSet<_> = chats
        .iter()
        .flat_map(|chat| &chat.members)
        .filter_map(|member| member.mri.strip_prefix("8:orgid:"))
        .collect();
    users.retain(|id, profile| !is_outside(profile) || members.contains(id.as_str()));
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn guests_and_other_tenants_are_from_elsewhere() {
        let guest = Profile { user_principal_name: Some("ann_fabrikam.com#EXT#@contoso.com".into()), ..Default::default() };
        assert!(is_from_elsewhere(&guest));
        assert!(is_from_elsewhere(&outsider("ann", "Ann").unwrap()));
        assert!(!is_from_elsewhere(&colleague("bob").1));
    }

    fn chat(members: &[&str]) -> Chat {
        let members: Vec<_> = members.iter().map(|id| json!({ "mri": format!("8:orgid:{id}") })).collect();
        serde_json::from_value(json!({ "id": "19:chat", "members": members })).unwrap()
    }

    fn colleague(id: &str) -> (String, Profile) {
        (id.to_string(), Profile { id: id.to_string(), ..Default::default() })
    }

    fn outsider(id: &str, name: &str) -> Option<Profile> {
        let short = json!({ "mri": format!("8:orgid:{id}"), "displayName": name, "tenantName": "Fabrikam" });
        profile(serde_json::from_value(short).unwrap())
    }

    #[test]
    fn asks_once_for_members_without_a_profile() {
        let chats = [chat(&["me", "ann"]), chat(&["me", "ann", "bob"])];
        let users = HashMap::from([colleague("me")]);
        assert_eq!(missing(&chats, &users, &HashSet::new()), ["8:orgid:ann", "8:orgid:bob"]);
        let asked = HashSet::from(["8:orgid:ann".to_string()]);
        assert_eq!(missing(&chats, &users, &asked), ["8:orgid:bob"]);
    }

    #[test]
    fn the_directory_goes_before_an_outside_profile() {
        let mut users = HashMap::from([colleague("me")]);
        add(&mut users, [outsider("me", "Someone").unwrap(), outsider("ann", "Ann").unwrap()]);
        assert!(!is_outside(&users["me"]));
        assert!(is_outside(&users["ann"]));
        assert_eq!(users["ann"].company_name.as_deref(), Some("Fabrikam"));
        assert_eq!(outsider("ann", " "), None);
    }

    #[test]
    fn forgets_outsiders_without_a_chat_but_no_colleagues() {
        let mut users = HashMap::from([colleague("me"), colleague("carl")]);
        add(&mut users, [outsider("ann", "Ann").unwrap(), outsider("bob", "Bob").unwrap()]);
        forget_strangers(&mut users, &[chat(&["me", "ann"])]);
        let mut left: Vec<_> = users.keys().map(String::as_str).collect();
        left.sort();
        assert_eq!(left, ["ann", "carl", "me"]);
    }
}
