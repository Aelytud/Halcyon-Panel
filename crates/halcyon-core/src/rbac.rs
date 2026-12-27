use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;

use kronos_rbac::{
    AccessLevel, PermissionCatalog, PermissionDef, RbacConfig, RbacService, RbacStore,
};
use uuid::Uuid;

use crate::config::Config;
use crate::models::{OwnerType, Server};

pub const PERM_TOKENS_MANAGE: &str = "tokens.manage";

pub const ALL_PERMISSIONS: &[&str] = &[
    "server.view",
    "server.create",
    "server.delete",
    "server.power",
    "server.console.read",
    "server.console.write",
    "server.files.read",
    "server.files.write",
    "server.backups.manage",
    "server.schedules.manage",
    "server.config.edit",
    "server.mods.manage",
    "server.access.manage",
    "vm.vnc",
    "vm.snapshot",
    "node.select",
    "template.manage",
    "egg.import",
    "admin.rbac",
    "admin.cluster",
    PERM_TOKENS_MANAGE,
    "rbac.read",
    "rbac.manage",
];

pub const PERMISSIONS: &[PermissionDef] = &[
    PermissionDef {
        key: "server.view",
        domain: "Servers",
        label: "View servers",
        description: "See owned and shared game servers, status, ports, and live node placement.",
        access: AccessLevel::Read,
    },
    PermissionDef {
        key: "server.create",
        domain: "Servers",
        label: "Create servers",
        description: "Deploy new game servers or VMs from templates.",
        access: AccessLevel::Write,
    },
    PermissionDef {
        key: "server.power",
        domain: "Servers",
        label: "Power controls",
        description: "Start, stop, restart, or kill servers.",
        access: AccessLevel::Write,
    },
    PermissionDef {
        key: "server.delete",
        domain: "Servers",
        label: "Delete servers",
        description: "Permanently remove server workloads and storage.",
        access: AccessLevel::Manage,
    },
    PermissionDef {
        key: "server.console.read",
        domain: "Console & files",
        label: "Read live console",
        description: "Stream console logs and server output.",
        access: AccessLevel::Read,
    },
    PermissionDef {
        key: "server.console.write",
        domain: "Console & files",
        label: "Send console commands",
        description: "Execute interactive console commands on running servers.",
        access: AccessLevel::Write,
    },
    PermissionDef {
        key: "server.files.read",
        domain: "Console & files",
        label: "Browse & read files",
        description: "List directories and inspect server configuration files.",
        access: AccessLevel::Read,
    },
    PermissionDef {
        key: "server.files.write",
        domain: "Console & files",
        label: "Edit & delete files",
        description: "Modify, create, or delete files inside server volumes.",
        access: AccessLevel::Write,
    },
    PermissionDef {
        key: "server.backups.manage",
        domain: "Configuration & operations",
        label: "Manage backups",
        description: "Create, inspect, and restore server backups.",
        access: AccessLevel::Write,
    },
    PermissionDef {
        key: "server.schedules.manage",
        domain: "Configuration & operations",
        label: "Manage schedules",
        description: "Configure recurring restarts, backups, and commands.",
        access: AccessLevel::Write,
    },
    PermissionDef {
        key: "server.config.edit",
        domain: "Configuration & operations",
        label: "Edit startup & variables",
        description: "Update startup variables, scheduling mode, and node placement.",
        access: AccessLevel::Write,
    },
    PermissionDef {
        key: "server.mods.manage",
        domain: "Configuration & operations",
        label: "Manage plugins & mods",
        description: "Install or remove server mods and plugins.",
        access: AccessLevel::Write,
    },
    PermissionDef {
        key: "server.access.manage",
        domain: "Configuration & operations",
        label: "Manage server access",
        description: "Invite co-owners, operators, and viewers onto shared servers.",
        access: AccessLevel::Manage,
    },
    PermissionDef {
        key: "vm.vnc",
        domain: "Virtual machines",
        label: "VNC console access",
        description: "Attach to VNC consoles on virtual machine runtimes.",
        access: AccessLevel::Write,
    },
    PermissionDef {
        key: "vm.snapshot",
        domain: "Virtual machines",
        label: "Manage VM snapshots",
        description: "Capture and restore VM snapshots.",
        access: AccessLevel::Write,
    },
    PermissionDef {
        key: "node.select",
        domain: "Cluster & templates",
        label: "Pin preferred node",
        description: "Override automatic scheduling and pin workloads to specific nodes.",
        access: AccessLevel::Manage,
    },
    PermissionDef {
        key: "template.manage",
        domain: "Cluster & templates",
        label: "Manage templates",
        description: "Create, update, and delete game server templates.",
        access: AccessLevel::Manage,
    },
    PermissionDef {
        key: "egg.import",
        domain: "Cluster & templates",
        label: "Import Pterodactyl eggs",
        description: "Convert Pterodactyl egg JSON manifests into Halcyon templates.",
        access: AccessLevel::Manage,
    },
    PermissionDef {
        key: "admin.cluster",
        domain: "Cluster & access",
        label: "Cluster superuser",
        description: "Full access across all user and group servers on every cluster node.",
        access: AccessLevel::Manage,
    },
    PermissionDef {
        key: "admin.rbac",
        domain: "Cluster & access",
        label: "Manage sub-users & legacy RBAC",
        description: "Manage server grants and legacy role mappings.",
        access: AccessLevel::Manage,
    },
    PermissionDef {
        key: PERM_TOKENS_MANAGE,
        domain: "Cluster & access",
        label: "Manage personal API tokens",
        description: "Create and revoke personal Bearer API tokens.",
        access: AccessLevel::Write,
    },
    PermissionDef {
        key: "rbac.read",
        domain: "Cluster & access",
        label: "View access groups",
        description: "Inspect Authentik group mappings and permissions.",
        access: AccessLevel::Read,
    },
    PermissionDef {
        key: "rbac.manage",
        domain: "Cluster & access",
        label: "Manage access groups",
        description: "Create, edit, and delete Authentik group permission assignments.",
        access: AccessLevel::Manage,
    },
];

pub const SERVER_GRANTABLE_PERMISSIONS: &[&str] = &[
    "server.view",
    "server.power",
    "server.delete",
    "server.console.read",
    "server.console.write",
    "server.files.read",
    "server.files.write",
    "server.backups.manage",
    "server.schedules.manage",
    "server.config.edit",
    "server.mods.manage",
    "server.access.manage",
    "vm.vnc",
    "vm.snapshot",
    PERM_TOKENS_MANAGE,
];

pub const DEFAULT_ACCESS_PERMISSIONS: &[&str] = &[
    "server.view",
    "server.create",
    "server.power",
    "server.console.read",
    "server.console.write",
    "server.files.read",
    "server.files.write",
    "server.backups.manage",
    "server.schedules.manage",
    "server.config.edit",
    "server.mods.manage",
    "server.access.manage",
    "vm.vnc",
    "vm.snapshot",
    PERM_TOKENS_MANAGE,
];

pub fn catalog() -> PermissionCatalog {
    PermissionCatalog::new(PERMISSIONS)
}

pub fn default_rbac_config() -> RbacConfig {
    RbacConfig::for_app("halcyon")
}

pub fn build_rbac_service(store: Arc<dyn RbacStore>, cfg: &Config) -> RbacService {
    let mut bootstrap_admins = Vec::new();
    if let Some(groups) = cfg.auth.roles.get("admin") {
        bootstrap_admins.extend(groups.iter().cloned());
    }
    RbacService::new(
        store,
        catalog(),
        cfg.rbac.clone(),
        DEFAULT_ACCESS_PERMISSIONS.iter().copied(),
        bootstrap_admins,
    )
    .with_directory(kronos_rbac::Directory::new(
        &cfg.rbac.directory,
        &cfg.auth.oidc,
    ))
}

#[derive(Debug, Clone)]
pub struct Actor {
    pub user_id: Uuid,
    pub username: String,
    pub email: Option<String>,
    pub group_ids: HashSet<Uuid>,
    pub group_names: Vec<String>,
    pub role_names: Vec<String>,
    pub permissions: HashSet<String>,
    /// What the API token of this request is limited to; `None` = no limit.
    pub token_scopes: Option<BTreeSet<String>>,
}

impl Actor {
    /// Owning a server or a grant on it never gives an API token more than its scopes.
    fn token_allows(&self, perm: &str) -> bool {
        self.token_scopes.as_ref().is_none_or(|s| s.contains(perm))
    }

    pub fn is_admin(&self) -> bool {
        self.permissions.contains("admin.rbac")
            || self.permissions.contains("admin.cluster")
            || self.permissions.contains("rbac.manage")
            || self.permissions.contains("*")
    }

    pub fn has_global_permission(&self, perm: &str) -> bool {
        self.is_admin() || self.permissions.contains(perm)
    }
}

#[derive(Debug, Clone)]
pub struct ServerPermissionGrant {
    pub principal_type: OwnerType,
    pub principal_id: Uuid,
    pub permissions: HashSet<String>,
}

/// Returns `true` if `principal` directly owns `server` (either as user owner or group member).
pub fn is_server_owner(principal: &Actor, server: &Server) -> bool {
    match server.owner_type {
        OwnerType::User => server.owner_user_id == Some(principal.user_id),
        OwnerType::Group => server
            .owner_group_id
            .is_some_and(|gid| principal.group_ids.contains(&gid)),
    }
}

/// Returns `true` if `principal` can manage sub-user/group permissions on `server`.
pub fn can_manage_server_access(
    principal: &Actor,
    server: &Server,
    extra_grants: &[ServerPermissionGrant],
) -> bool {
    principal.is_admin()
        || (is_server_owner(principal, server) && principal.token_allows("server.access.manage"))
        || can_access_server(principal, server, "server.access.manage", extra_grants)
}

/// Evaluates whether `principal` can perform `required_perm` on `server`.
///
/// Rules:
/// 1. Global cluster/RBAC admins always have access.
/// 2. If `server.owner_type == User` and `server.owner_user_id == Some(principal.user_id)`,
///    the user must hold `required_perm` in their synced Authentik role permissions.
/// 3. If `server.owner_type == Group` and `server.owner_group_id` is in `principal.group_ids`,
///    the user must hold `required_perm` in their synced Authentik role permissions.
/// 4. Otherwise, explicit per-server grants for the user or one of their groups may grant `required_perm`
///    (wildcards `"*"` in per-server grants are never honored).
pub fn can_access_server(
    principal: &Actor,
    server: &Server,
    required_perm: &str,
    extra_grants: &[ServerPermissionGrant],
) -> bool {
    if principal.is_admin() {
        return true;
    }
    if !principal.token_allows(required_perm) {
        return false;
    }

    if is_server_owner(principal, server) && principal.permissions.contains(required_perm) {
        return true;
    }

    for grant in extra_grants {
        let matches = match grant.principal_type {
            OwnerType::User => grant.principal_id == principal.user_id,
            OwnerType::Group => principal.group_ids.contains(&grant.principal_id),
        };
        if matches && grant.permissions.contains(required_perm) {
            return true;
        }
    }

    false
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use chrono::Utc;

    use super::*;
    use crate::models::{ResourceLimits, RuntimeKind, SchedulingMode, ServerRole, ServerStatus};

    fn sample_server(owner_type: OwnerType, owner_id: Uuid) -> Server {
        Server {
            id: Uuid::new_v4(),
            name: "mc-friends".to_string(),
            slug: "mc-friends".to_string(),
            template_id: Uuid::new_v4(),
            template_slug: "minecraft-paper".to_string(),
            runtime: RuntimeKind::K8sPod,
            owner_type,
            owner_user_id: (owner_type == OwnerType::User).then_some(owner_id),
            owner_group_id: (owner_type == OwnerType::Group).then_some(owner_id),
            owner_name: None,
            preferred_node: Some("pve-01".to_string()),
            scheduling_mode: SchedulingMode::Preferred,
            k8s_namespace: "halcyon-games".to_string(),
            storage_class: "longhorn-game-fast".to_string(),
            storage_size_gi: 20,
            env_vars: HashMap::new(),
            resource_limits: ResourceLimits::default(),
            status: ServerStatus::Running,
            status_message: None,
            banner_revision: None,
            icon_revision: None,
            image: None,
            active_node: Some("pve-01".to_string()),
            ports: Vec::new(),
            dns_name: None,
            dns_public: false,
            dns_srv_service: None,
            dns_srv_port: None,
            load_balancer_id: None,
            load_balancer_name: None,
            load_balancer_internal_ip: None,
            load_balancer_sharing_key: None,
            dns_domain_id: None,
            dns_fqdn: None,
            quota_exempt: false,
            created_at: Utc::now(),
            updated_at: Utc::now(),
        }
    }

    fn principal_with(user_id: Uuid, group_ids: Vec<Uuid>, perms: Vec<&str>) -> Actor {
        Actor {
            user_id,
            username: "elia".to_string(),
            email: None,
            group_ids: group_ids.into_iter().collect(),
            group_names: Vec::new(),
            role_names: Vec::new(),
            permissions: perms.into_iter().map(ToString::to_string).collect(),
            token_scopes: None,
        }
    }

    #[test]
    fn user_owner_needs_role_permission() {
        let uid = Uuid::new_v4();
        let other = Uuid::new_v4();
        let srv = sample_server(OwnerType::User, uid);

        let owner = principal_with(uid, vec![], vec!["server.view", "server.power"]);
        assert!(can_access_server(&owner, &srv, "server.power", &[]));
        assert!(!can_access_server(&owner, &srv, "server.files.write", &[]));

        let stranger = principal_with(other, vec![], vec!["server.view", "server.power"]);
        assert!(!can_access_server(&stranger, &srv, "server.view", &[]));
    }

    #[test]
    fn group_owner_grants_access_to_group_members() {
        let uid = Uuid::new_v4();
        let gid = Uuid::new_v4();
        let srv = sample_server(OwnerType::Group, gid);

        let member = principal_with(uid, vec![gid], vec!["server.view", "server.console.read"]);
        assert!(can_access_server(&member, &srv, "server.console.read", &[]));
        assert!(!can_access_server(&member, &srv, "server.delete", &[]));

        let non_member = principal_with(uid, vec![Uuid::new_v4()], vec!["server.view"]);
        assert!(!can_access_server(&non_member, &srv, "server.view", &[]));
    }

    #[test]
    fn admin_and_extra_grants_work() {
        let uid = Uuid::new_v4();
        let owner_uid = Uuid::new_v4();
        let srv = sample_server(OwnerType::User, owner_uid);

        let admin = principal_with(uid, vec![], vec!["admin.cluster"]);
        assert!(can_access_server(&admin, &srv, "server.delete", &[]));

        let guest = principal_with(uid, vec![], vec![]);
        let grant = ServerPermissionGrant {
            principal_type: OwnerType::User,
            principal_id: uid,
            permissions: ["server.console.read"]
                .into_iter()
                .map(ToString::to_string)
                .collect(),
        };
        assert!(can_access_server(
            &guest,
            &srv,
            "server.console.read",
            &[grant]
        ));
        assert!(!can_access_server(&guest, &srv, "server.power", &[]));
    }

    #[test]
    fn wildcard_extra_grant_is_ignored_and_owner_check_works() {
        let uid = Uuid::new_v4();
        let gid = Uuid::new_v4();
        let owner_uid = Uuid::new_v4();
        let user_srv = sample_server(OwnerType::User, owner_uid);
        let group_srv = sample_server(OwnerType::Group, gid);

        let guest = principal_with(uid, vec![gid], vec![]);
        assert!(!is_server_owner(&guest, &user_srv));
        assert!(is_server_owner(&guest, &group_srv));

        let wildcard_grant = ServerPermissionGrant {
            principal_type: OwnerType::User,
            principal_id: uid,
            permissions: ["*"].into_iter().map(ToString::to_string).collect(),
        };
        assert!(!can_access_server(
            &guest,
            &user_srv,
            "server.delete",
            &[wildcard_grant]
        ));
    }

    #[test]
    fn server_roles_grant_expected_access() {
        let uid = Uuid::new_v4();
        let owner_uid = Uuid::new_v4();
        let srv = sample_server(OwnerType::User, owner_uid);
        let guest = principal_with(uid, vec![], vec![]);

        let co_owner_grant = ServerPermissionGrant {
            principal_type: OwnerType::User,
            principal_id: uid,
            permissions: ServerRole::CoOwner
                .permissions()
                .iter()
                .map(ToString::to_string)
                .collect(),
        };
        assert!(can_access_server(
            &guest,
            &srv,
            "server.delete",
            std::slice::from_ref(&co_owner_grant)
        ));
        assert!(can_manage_server_access(&guest, &srv, &[co_owner_grant]));

        let viewer_grant = ServerPermissionGrant {
            principal_type: OwnerType::User,
            principal_id: uid,
            permissions: ServerRole::Viewer
                .permissions()
                .iter()
                .map(ToString::to_string)
                .collect(),
        };
        assert!(can_access_server(
            &guest,
            &srv,
            "server.view",
            std::slice::from_ref(&viewer_grant)
        ));
        assert!(!can_access_server(
            &guest,
            &srv,
            "server.power",
            &[viewer_grant]
        ));
    }

    #[test]
    fn a_limited_token_gets_no_more_from_grants_or_ownership() {
        let owner_id = Uuid::new_v4();
        let srv = sample_server(OwnerType::User, owner_id);
        let grant = |user: Uuid| ServerPermissionGrant {
            principal_type: OwnerType::User,
            principal_id: user,
            permissions: ["server.view", "server.console.write"]
                .map(ToString::to_string)
                .into(),
        };
        let scopes = Some(BTreeSet::from(["server.view".to_string()]));

        let mut guest = principal_with(Uuid::new_v4(), vec![], vec!["server.view"]);
        let grants = [grant(guest.user_id)];
        assert!(can_access_server(
            &guest,
            &srv,
            "server.console.write",
            &grants
        ));
        guest.token_scopes.clone_from(&scopes);
        assert!(can_access_server(&guest, &srv, "server.view", &grants));
        assert!(!can_access_server(
            &guest,
            &srv,
            "server.console.write",
            &grants
        ));

        let mut owner = principal_with(owner_id, vec![], vec!["server.view"]);
        assert!(can_manage_server_access(&owner, &srv, &[]));
        owner.token_scopes = scopes;
        assert!(!can_manage_server_access(&owner, &srv, &[]));
    }
}
