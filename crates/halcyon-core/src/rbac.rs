use std::collections::HashSet;

use uuid::Uuid;

use crate::models::{OwnerType, Server};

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
    "vm.vnc",
    "vm.snapshot",
    "node.select",
    "template.manage",
    "egg.import",
    "admin.rbac",
    "admin.cluster",
];

#[derive(Debug, Clone)]
pub struct Principal {
    pub user_id: Uuid,
    pub username: String,
    pub email: Option<String>,
    pub group_ids: HashSet<Uuid>,
    pub group_names: Vec<String>,
    pub role_names: Vec<String>,
    pub permissions: HashSet<String>,
}

impl Principal {
    pub fn is_admin(&self) -> bool {
        self.permissions.contains("admin.rbac")
            || self.permissions.contains("admin.cluster")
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

/// Evaluates whether `principal` can perform `required_perm` on `server`.
///
/// Rules:
/// 1. Global cluster/RBAC admins always have access.
/// 2. If `server.owner_type == User` and `server.owner_user_id == Some(principal.user_id)`,
///    the user must hold `required_perm` in their synced Authentik role permissions.
/// 3. If `server.owner_type == Group` and `server.owner_group_id` is in `principal.group_ids`,
///    the user must hold `required_perm` in their synced Authentik role permissions.
/// 4. Otherwise, explicit per-server grants for the user or one of their groups may grant `required_perm`.
pub fn can_access_server(
    principal: &Principal,
    server: &Server,
    required_perm: &str,
    extra_grants: &[ServerPermissionGrant],
) -> bool {
    if principal.is_admin() {
        return true;
    }

    let is_owner = match server.owner_type {
        OwnerType::User => server.owner_user_id == Some(principal.user_id),
        OwnerType::Group => server
            .owner_group_id
            .is_some_and(|gid| principal.group_ids.contains(&gid)),
    };

    if is_owner && principal.permissions.contains(required_perm) {
        return true;
    }

    for grant in extra_grants {
        let matches = match grant.principal_type {
            OwnerType::User => grant.principal_id == principal.user_id,
            OwnerType::Group => principal.group_ids.contains(&grant.principal_id),
        };
        if matches && (grant.permissions.contains(required_perm) || grant.permissions.contains("*"))
        {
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
    use crate::models::{ResourceLimits, RuntimeKind, SchedulingMode, ServerStatus};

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
            active_node: Some("pve-01".to_string()),
            ports: Vec::new(),
            created_at: Utc::now(),
            updated_at: Utc::now(),
        }
    }

    fn principal_with(user_id: Uuid, group_ids: Vec<Uuid>, perms: Vec<&str>) -> Principal {
        Principal {
            user_id,
            username: "elia".to_string(),
            email: None,
            group_ids: group_ids.into_iter().collect(),
            group_names: Vec::new(),
            role_names: Vec::new(),
            permissions: perms.into_iter().map(ToString::to_string).collect(),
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
}
