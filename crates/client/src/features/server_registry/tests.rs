use cheenhub_contracts::realtime::{ServerRoleKind, ServerRolePermission};

use super::*;

fn role(id: &str) -> ServerRoleSummary {
    ServerRoleSummary {
        role_id: id.to_owned(),
        name: id.to_owned(),
        color: "#94a3b8".to_owned(),
        kind: ServerRoleKind::Custom,
        permissions: vec![ServerRolePermission::ManageRooms],
    }
}

fn server(id: &str) -> ServerSummary {
    ServerSummary {
        id: id.to_owned(),
        name: "Сервер".to_owned(),
        avatar_url: Some("/avatar.png".to_owned()),
        is_owner: false,
        is_member: true,
        roles: vec![role("old")],
        member_role_ids: vec!["old".to_owned()],
    }
}

#[test]
fn server_name_lookup_returns_only_the_requested_name() {
    let mut first = server("one");
    first.name = "Первый".to_owned();
    let mut second = server("two");
    second.name = "Второй".to_owned();
    let registry = RegistryData {
        servers: vec![first, second],
        ..RegistryData::default()
    };

    assert_eq!(registry.name("two"), Some("Второй".to_owned()));
    assert_eq!(registry.name("missing"), None);
}

#[test]
fn saved_roles_replace_stale_roles_without_changing_other_servers_or_metadata() {
    let original = server("one");
    let other = server("two");
    let mut registry = RegistryData {
        servers: vec![original.clone(), other.clone()],
        ..RegistryData::default()
    };
    registry.update_roles("one", vec![role("old"), role("new")]);
    assert_eq!(registry.servers[0].roles, vec![role("old"), role("new")]);
    assert_eq!(registry.servers[0].name, original.name);
    assert_eq!(registry.servers[0].avatar_url, original.avatar_url);
    assert_eq!(
        registry.servers[0].member_role_ids,
        original.member_role_ids
    );
    assert_eq!(registry.servers[1], other);
}

#[test]
fn deleted_roles_remove_current_user_assignments() {
    let mut registry = RegistryData {
        servers: vec![server("one")],
        ..RegistryData::default()
    };
    registry.update_roles("one", vec![role("new")]);
    assert!(registry.servers[0].member_role_ids.is_empty());
    assert!(!ServerPermissions::from_server(&registry.servers[0]).can_manage_rooms);
}

#[test]
fn saved_permission_changes_apply_to_an_existing_assignment() {
    let mut registry = RegistryData {
        servers: vec![server("one")],
        ..RegistryData::default()
    };
    assert!(ServerPermissions::from_server(&registry.servers[0]).can_manage_rooms);
    let mut edited = role("old");
    edited.permissions.clear();
    registry.update_roles("one", vec![edited]);
    assert_eq!(registry.servers[0].member_role_ids, vec!["old"]);
    assert!(!ServerPermissions::from_server(&registry.servers[0]).can_manage_rooms);
}

#[test]
fn role_response_for_an_unavailable_server_does_not_create_an_entry() {
    let mut registry = RegistryData {
        servers: vec![server("one")],
        ..RegistryData::default()
    };
    assert!(!registry.update_roles("unavailable", vec![role("new")]));
    assert_eq!(registry.servers, vec![server("one")]);
}

#[test]
fn nickname_colors_use_server_role_order_and_cached_author_assignments() {
    let mut server = server("server");
    let mut owner = role("owner");
    owner.kind = ServerRoleKind::Owner;
    owner.color = "#facc15".to_owned();
    let mut higher = role("higher");
    higher.color = "#ef4444".to_owned();
    let mut lower = role("lower");
    lower.color = "#22c55e".to_owned();
    let mut member = role("member");
    member.kind = ServerRoleKind::Member;
    member.color = "#94a3b8".to_owned();
    server.roles = vec![owner, higher, lower, member];
    let registry = RegistryData {
        servers: vec![server],
        ..RegistryData::default()
    };
    let mut cache = AuthorRoleCache::default();
    cache.set_user("server", "owner-user", vec!["owner".to_owned()]);
    cache.set_user(
        "server",
        "member-user",
        vec!["lower".to_owned(), "higher".to_owned()],
    );
    cache.set_user("server", "plain-user", vec!["member".to_owned()]);

    assert_eq!(
        registry
            .role_color("server", "owner-user", &cache)
            .as_deref(),
        Some("#facc15")
    );
    assert_eq!(
        registry
            .role_color("server", "member-user", &cache)
            .as_deref(),
        Some("#ef4444")
    );
    assert_eq!(
        registry
            .role_color("server", "plain-user", &cache)
            .as_deref(),
        Some("#94a3b8")
    );
    assert_eq!(registry.role_color("server", "server", &cache), None);
    assert_eq!(registry.role_color("server", "unknown-user", &cache), None);
    assert_eq!(registry.role_color("unknown", "plain-user", &cache), None);
}

#[test]
fn default_roles_include_owner_even_without_membership_row() {
    let mut server = server("server");
    let mut owner = role("owner");
    owner.kind = ServerRoleKind::Owner;
    let mut member = role("member");
    member.kind = ServerRoleKind::Member;
    server.roles = vec![owner, member];
    assert_eq!(
        with_default_roles(&server, &[], true),
        vec!["owner", "member"]
    );
    assert_eq!(with_default_roles(&server, &[], false), vec!["member"]);
}

#[test]
fn removed_member_immediately_loses_cached_role_color() {
    let registry = RegistryData {
        servers: vec![server("server")],
        ..RegistryData::default()
    };
    let mut cache = AuthorRoleCache::default();
    cache.set_user("server", "removed", vec!["old".to_owned()]);
    cache.set_user("server", "remaining", vec!["old".to_owned()]);
    cache.invalidate_user("server", "removed");
    assert_eq!(registry.role_color("server", "removed", &cache), None);
    assert_eq!(
        registry
            .role_color("server", "remaining", &cache)
            .as_deref(),
        Some("#94a3b8")
    );
}

#[test]
fn catalog_started_before_role_change_cannot_restore_revoked_permission() {
    let old = server("one");
    let mut registry = RegistryData {
        servers: vec![old.clone()],
        ..RegistryData::default()
    };
    let generation = registry.generation;
    let mut edited = role("old");
    edited.permissions.clear();
    registry.update_roles("one", vec![edited]);
    let mut cache = AuthorRoleCache::default();
    assert!(!registry.replace_catalog(generation, &[old], &mut cache));
    assert!(!ServerPermissions::from_server(&registry.servers[0]).can_manage_rooms);
}

#[test]
fn catalog_started_before_member_role_change_cannot_restore_assignment() {
    let old = server("one");
    let mut registry = RegistryData {
        servers: vec![old.clone()],
        ..RegistryData::default()
    };
    let generation = registry.generation;
    registry.update_member_roles("one", Vec::new());
    let mut cache = AuthorRoleCache::default();
    assert!(!registry.replace_catalog(generation, &[old], &mut cache));
    assert!(registry.servers[0].member_role_ids.is_empty());

    let fresh_generation = registry.generation;
    let mut fresh = server("one");
    fresh.member_role_ids.clear();
    assert!(registry.replace_catalog(fresh_generation, &[fresh.clone()], &mut cache));
    assert_eq!(registry.servers, vec![fresh]);
}

#[test]
fn role_event_for_unknown_server_invalidates_inflight_catalog() {
    let mut registry = RegistryData::default();
    let generation = registry.generation;
    assert!(!registry.update_roles("one", vec![role("new")]));
    assert!(!registry.replace_catalog(
        generation,
        &[server("one")],
        &mut AuthorRoleCache::default()
    ));
    assert!(registry.servers.is_empty());
}
