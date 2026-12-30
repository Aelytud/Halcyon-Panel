use axum::Json;
use axum::extract::State;
use serde_json::{Value, json};

use crate::state::AppState;

/// Generates the `OpenAPI` 3.1.0 specification for the Halcyon HTTP/WebSocket API.
#[must_use]
pub fn openapi_document(public_url: Option<&str>) -> Value {
    let servers = public_url.filter(|s| !s.trim().is_empty()).map_or_else(
        || vec![json!({ "url": "/" })],
        |u| vec![json!({ "url": u })],
    );

    json!({
        "openapi": "3.1.0",
        "info": {
            "title": "Halcyon API",
            "version": env!("CARGO_PKG_VERSION"),
            "description": "Kubernetes-native game server and VM control plane. Authenticate with session cookies or `Authorization: Bearer kt_...` personal API tokens."
        },
        "servers": servers,
        "security": [{ "bearerAuth": [] }],
        "components": {
            "securitySchemes": {
                "bearerAuth": {
                    "type": "http",
                    "scheme": "bearer",
                    "bearerFormat": "kt_...",
                    "description": "Personal API token created via POST /api/v1/tokens or API tokens page."
                }
            },
            "schemas": {
                "ProblemDetails": {
                    "type": "object",
                    "required": ["code", "status"],
                    "properties": {
                        "type": { "type": "string" },
                        "title": { "type": "string" },
                        "status": { "type": "integer" },
                        "code": { "type": "string" },
                        "detail": { "type": "string" },
                        "errors": { "type": "array", "items": { "type": "object" } }
                    }
                },
                "CreateTokenRequest": {
                    "type": "object",
                    "required": ["name"],
                    "properties": {
                        "name": { "type": "string", "minLength": 1, "maxLength": 64 },
                        "scopes": { "type": ["array", "null"], "items": { "type": "string" } },
                        "expiresInDays": { "type": ["integer", "null"], "minimum": 1, "maximum": 3650 }
                    }
                },
                "PowerRequest": {
                    "type": "object",
                    "required": ["action"],
                    "properties": {
                        "action": { "type": "string", "enum": ["start", "stop", "restart", "kill"] }
                    }
                },
                "ConsoleCommandRequest": {
                    "type": "object",
                    "required": ["command"],
                    "properties": {
                        "command": { "type": "string", "minLength": 1, "maxLength": 4096 }
                    }
                }
            }
        },
        "paths": {
            "/api/v1/openapi.json": {
                "get": {
                    "tags": ["Meta"],
                    "operationId": "getOpenApi",
                    "summary": "Get OpenAPI 3.1 specification",
                    "security": [],
                    "responses": { "200": { "description": "OpenAPI JSON document" } }
                }
            },
            "/api/v1/auth/config": { "get": { "tags": ["Auth"], "operationId": "getAuthConfig", "summary": "List enabled authentication methods", "security": [], "responses": { "200": { "description": "Auth methods" } } } },
            "/api/v1/auth/me": { "get": { "tags": ["Auth"], "operationId": "getMe", "summary": "Get authenticated principal", "responses": { "200": { "description": "Current principal" } } } },
            "/api/v1/auth/login": { "post": { "tags": ["Auth"], "operationId": "localLogin", "summary": "Sign in with local username/password", "security": [], "responses": { "200": { "description": "Signed in" } } } },
            "/api/v1/auth/logout": { "post": { "tags": ["Auth"], "operationId": "logout", "summary": "End session", "responses": { "200": { "description": "Signed out" } } } },
            "/api/v1/access": {
                "get": { "tags": ["Access"], "operationId": "getAccess", "summary": "Get resolved Halcyon actor, roles, and permissions", "responses": { "200": { "description": "Access profile" } } }
            },
            "/api/v1/quotas/me": {
                "get": { "tags": ["Quotas"], "operationId": "getMyQuotas", "summary": "Get effective user and group resource quotas and live usage", "responses": { "200": { "description": "Quota summary" } } }
            },
            "/api/v1/load-balancers": {
                "get": { "tags": ["Networking"], "operationId": "listLoadBalancers", "summary": "List LoadBalancer endpoints the caller may assign to servers", "responses": { "200": { "description": "Allowed LoadBalancers" } } }
            },
            "/api/v1/dns": {
                "get": { "tags": ["DNS"], "operationId": "getDnsInfo", "summary": "List connected domains, default domain, and port range settings", "responses": { "200": { "description": "DNS capabilities and domains" } } }
            },
            "/api/v1/dns/check": {
                "get": { "tags": ["DNS"], "operationId": "checkDnsName", "summary": "Validate subdomain/apex availability on a domain", "responses": { "200": { "description": "Availability check" } } }
            },
            "/api/v1/admin/networking": {
                "get": { "tags": ["Admin"], "operationId": "getAdminNetworking", "summary": "Read global networking defaults", "x-required-permissions": ["admin.cluster"], "responses": { "200": { "description": "Networking settings" } } },
                "put": { "tags": ["Admin"], "operationId": "updateAdminNetworking", "summary": "Update global port range and IP hiding settings", "x-required-permissions": ["admin.cluster"], "responses": { "200": { "description": "Updated networking settings" } } }
            },
            "/api/v1/admin/load-balancers": {
                "get": { "tags": ["Admin"], "operationId": "listAdminLoadBalancers", "summary": "List all configured LoadBalancers", "x-required-permissions": ["admin.cluster"], "responses": { "200": { "description": "LoadBalancers" } } },
                "post": { "tags": ["Admin"], "operationId": "createAdminLoadBalancer", "summary": "Create a new shared LoadBalancer endpoint", "x-required-permissions": ["admin.cluster"], "responses": { "201": { "description": "Created LoadBalancer" } } }
            },
            "/api/v1/admin/load-balancers/{id}": {
                "patch": { "tags": ["Admin"], "operationId": "updateAdminLoadBalancer", "summary": "Update a LoadBalancer endpoint", "x-required-permissions": ["admin.cluster"], "responses": { "200": { "description": "Updated LoadBalancer" } } },
                "delete": { "tags": ["Admin"], "operationId": "deleteAdminLoadBalancer", "summary": "Delete an unused LoadBalancer endpoint", "x-required-permissions": ["admin.cluster"], "responses": { "200": { "description": "Deleted" } } }
            },
            "/api/v1/admin/domains": {
                "get": { "tags": ["Admin"], "operationId": "listAdminDomains", "summary": "List connected DNS domains", "x-required-permissions": ["admin.cluster"], "responses": { "200": { "description": "Domains" } } },
                "post": { "tags": ["Admin"], "operationId": "createAdminDomain", "summary": "Add a connected DNS domain", "x-required-permissions": ["admin.cluster"], "responses": { "201": { "description": "Created domain" } } }
            },
            "/api/v1/admin/cloudflare/zones": {
                "get": { "tags": ["Admin"], "operationId": "listCloudflareZones", "summary": "List the domains in the connected Cloudflare account", "x-required-permissions": ["admin.cluster"], "responses": { "200": { "description": "Zones (id, name)" }, "503": { "description": "Cloudflare is not connected or did not answer" } } }
            },
            "/api/v1/admin/domains/{id}": {
                "patch": { "tags": ["Admin"], "operationId": "updateAdminDomain", "summary": "Update domain settings and default flags", "x-required-permissions": ["admin.cluster"], "responses": { "200": { "description": "Updated domain" } } },
                "delete": { "tags": ["Admin"], "operationId": "deleteAdminDomain", "summary": "Delete an unused domain", "x-required-permissions": ["admin.cluster"], "responses": { "200": { "description": "Deleted" } } }
            },
            "/api/v1/admin/quotas": {
                "get": { "tags": ["Admin"], "operationId": "listAdminQuotas", "summary": "List user and group resource quotas and live usage", "x-required-permissions": ["admin.cluster"], "responses": { "200": { "description": "Quotas" } } },
                "put": { "tags": ["Admin"], "operationId": "upsertAdminQuota", "summary": "Set CPU, memory, storage, and server count quotas", "x-required-permissions": ["admin.cluster"], "responses": { "200": { "description": "Saved quota" } } }
            },
            "/api/v1/tokens": {
                "get": { "tags": ["Tokens"], "operationId": "listTokens", "summary": "List personal API tokens", "x-required-permissions": ["tokens.manage"], "responses": { "200": { "description": "Token list" } } },
                "post": {
                    "tags": ["Tokens"],
                    "operationId": "createToken",
                    "summary": "Create a personal API token (session auth only)",
                    "x-required-permissions": ["tokens.manage"],
                    "requestBody": { "required": true, "content": { "application/json": { "schema": { "$ref": "#/components/schemas/CreateTokenRequest" } } } },
                    "responses": { "201": { "description": "Created token and plaintext secret" } }
                }
            },
            "/api/v1/tokens/{id}": {
                "delete": {
                    "tags": ["Tokens"],
                    "operationId": "revokeToken",
                    "summary": "Revoke an API token",
                    "x-required-permissions": ["tokens.manage"],
                    "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }],
                    "responses": { "204": { "description": "Revoked" } }
                }
            },
            "/api/v1/nodes": {
                "get": { "tags": ["Cluster"], "operationId": "listNodes", "summary": "List cluster nodes and capacity", "x-required-permissions": ["server.view", "server.create", "node.select"], "responses": { "200": { "description": "Node list" } } }
            },
            "/api/v1/audit-logs": {
                "get": {
                    "tags": ["Audit"],
                    "operationId": "listGlobalAuditLogs",
                    "summary": "List global audit log entries (admin)",
                    "x-required-permissions": ["admin.cluster"],
                    "parameters": [{ "name": "limit", "in": "query", "schema": { "type": "integer", "default": 100 } }],
                    "responses": { "200": { "description": "Audit logs" } }
                }
            },
            "/api/v1/templates": {
                "get": { "tags": ["Templates"], "operationId": "listTemplates", "summary": "List game/VM templates", "x-required-permissions": ["server.view", "server.create", "template.manage"], "responses": { "200": { "description": "Template list" } } },
                "post": { "tags": ["Templates"], "operationId": "upsertTemplate", "summary": "Create or update a template from YAML", "x-required-permissions": ["template.manage"], "responses": { "200": { "description": "Saved template" } } }
            },
            "/api/v1/templates/{id}": {
                "get": {
                    "tags": ["Templates"],
                    "operationId": "getTemplate",
                    "summary": "Get a template by UUID or slug",
                    "x-required-permissions": ["server.view", "server.create", "template.manage"],
                    "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string" } }],
                    "responses": { "200": { "description": "Template record" } }
                },
                "delete": {
                    "tags": ["Templates"],
                    "operationId": "deleteTemplate",
                    "summary": "Delete a template",
                    "x-required-permissions": ["template.manage"],
                    "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }],
                    "responses": { "200": { "description": "Deleted" } }
                }
            },
            "/api/v1/templates/import/pterodactyl": {
                "post": { "tags": ["Templates"], "operationId": "importPterodactylEgg", "summary": "Convert and import a Pterodactyl egg JSON", "x-required-permissions": ["egg.import", "template.manage"], "responses": { "200": { "description": "Imported template" } } }
            },
            "/api/v1/servers": {
                "get": { "tags": ["Servers"], "operationId": "listServers", "summary": "List accessible game servers", "x-required-permissions": ["server.view"], "responses": { "200": { "description": "Server list" } } },
                "post": { "tags": ["Servers"], "operationId": "createServer", "summary": "Deploy a new game server", "x-required-permissions": ["server.create"], "responses": { "201": { "description": "Created server" } } }
            },
            "/api/v1/servers/{id}": {
                "get": { "tags": ["Servers"], "operationId": "getServer", "summary": "Get server details and live status", "x-required-permissions": ["server.view"], "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }], "responses": { "200": { "description": "Server response" } } },
                "patch": { "tags": ["Servers"], "operationId": "updateServer", "summary": "Update server configuration, env, resources, or ownership", "x-required-permissions": ["server.config.edit"], "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }], "responses": { "200": { "description": "Updated server" } } },
                "delete": { "tags": ["Servers"], "operationId": "deleteServer", "summary": "Delete server and its Kubernetes workload/PVC", "x-required-permissions": ["server.delete"], "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }], "responses": { "200": { "description": "Deleted" } } }
            },
            "/api/v1/servers/{id}/banner": {
                "get": { "tags": ["Servers"], "operationId": "getServerBanner", "summary": "Read the server's own banner (WebP)", "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }], "responses": { "200": { "description": "Image" }, "404": { "description": "The server has no own banner" } } },
                "put": { "tags": ["Servers"], "operationId": "putServerBanner", "summary": "Set the server's own banner: base64 WebP up to 640 KiB, empty to go back to the game's", "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }], "responses": { "200": { "description": "New revision, null without one" } } }
            },
            "/api/v1/servers/{id}/icon": {
                "get": { "tags": ["Servers"], "operationId": "getServerIcon", "summary": "Read the server's own icon (WebP)", "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }], "responses": { "200": { "description": "Image" }, "404": { "description": "The server has no own icon" } } },
                "put": { "tags": ["Servers"], "operationId": "putServerIcon", "summary": "Set the server's own icon: base64 WebP up to 256 KiB, empty to go back to the game's", "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }], "responses": { "200": { "description": "New revision, null without one" } } }
            },
            "/api/v1/servers/{id}/power": {
                "post": {
                    "tags": ["Servers"],
                    "operationId": "powerServer",
                    "summary": "Execute start, stop, restart, or kill",
                    "x-required-permissions": ["server.power"],
                    "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }],
                    "requestBody": { "required": true, "content": { "application/json": { "schema": { "$ref": "#/components/schemas/PowerRequest" } } } },
                    "responses": { "200": { "description": "Updated server state" } }
                }
            },
            "/api/v1/servers/{id}/reinstall": {
                "post": { "tags": ["Servers"], "operationId": "reinstallServer", "summary": "Re-run server installer", "x-required-permissions": ["server.config.edit", "server.power"], "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }], "responses": { "200": { "description": "Reinstalling" } } }
            },
            "/api/v1/servers/{id}/stats": {
                "get": { "tags": ["Servers"], "operationId": "getServerStats", "summary": "Get CPU and memory use, and what the game says: version, players, map", "x-required-permissions": ["server.view"], "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }], "responses": { "200": { "description": "Server stats" } } }
            },
            "/api/v1/servers/{id}/yaml": {
                "get": { "tags": ["Servers"], "operationId": "getServerYaml", "summary": "Render generated Kubernetes manifests YAML", "x-required-permissions": ["server.view"], "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }], "responses": { "200": { "description": "Manifest YAML" } } }
            },
            "/api/v1/servers/{id}/logs": {
                "get": {
                    "tags": ["Console"],
                    "operationId": "getServerLogs",
                    "summary": "Fetch recent server console/container logs over HTTP",
                    "x-required-permissions": ["server.console.read"],
                    "parameters": [
                        { "name": "id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } },
                        { "name": "tailLines", "in": "query", "schema": { "type": "integer", "default": 200, "minimum": 1, "maximum": 5000 } }
                    ],
                    "responses": { "200": { "description": "Log text" } }
                }
            },
            "/api/v1/servers/{id}/console/command": {
                "post": {
                    "tags": ["Console"],
                    "operationId": "sendConsoleCommand",
                    "summary": "Send a command to server stdin over HTTP",
                    "x-required-permissions": ["server.console.write"],
                    "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }],
                    "requestBody": { "required": true, "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ConsoleCommandRequest" } } } },
                    "responses": { "200": { "description": "Command sent" } }
                }
            },
            "/api/v1/servers/{id}/console": {
                "get": { "tags": ["Console"], "operationId": "connectConsoleWs", "summary": "WebSocket interactive console stream", "x-required-permissions": ["server.console.read"], "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }], "responses": { "101": { "description": "WebSocket upgrade" } } }
            },
            "/api/v1/servers/{id}/ports": {
                "get": { "tags": ["Ports"], "operationId": "listServerPorts", "summary": "List configured server ports", "x-required-permissions": ["server.view"], "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }], "responses": { "200": { "description": "Port list" } } },
                "post": { "tags": ["Ports"], "operationId": "addServerPort", "summary": "Add a port mapping", "x-required-permissions": ["server.config.edit"], "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }], "responses": { "201": { "description": "Created port" } } }
            },
            "/api/v1/servers/{id}/ports/{portId}": {
                "delete": {
                    "tags": ["Ports"],
                    "operationId": "deleteServerPort",
                    "summary": "Remove a port mapping",
                    "x-required-permissions": ["server.config.edit"],
                    "parameters": [
                        { "name": "id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } },
                        { "name": "portId", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }
                    ],
                    "responses": { "200": { "description": "Deleted" } }
                }
            },
            "/api/v1/servers/{id}/files": {
                "get": { "tags": ["Files"], "operationId": "getServerFiles", "summary": "List directory or read text file", "x-required-permissions": ["server.files.read"], "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }, { "name": "path", "in": "query", "schema": { "type": "string" } }, { "name": "raw", "in": "query", "schema": { "type": "boolean" } }], "responses": { "200": { "description": "Directory entries or file text" } } },
                "put": { "tags": ["Files"], "operationId": "writeServerFile", "summary": "Write text file", "x-required-permissions": ["server.files.write"], "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }], "responses": { "200": { "description": "Saved" } } },
                "delete": { "tags": ["Files"], "operationId": "deleteServerFile", "summary": "Delete file or directory", "x-required-permissions": ["server.files.write"], "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }, { "name": "path", "in": "query", "required": true, "schema": { "type": "string" } }], "responses": { "200": { "description": "Deleted" } } }
            },
            "/api/v1/servers/{id}/files/mkdir": { "post": { "tags": ["Files"], "operationId": "mkdirServerFile", "summary": "Create directory", "x-required-permissions": ["server.files.write"], "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }], "responses": { "200": { "description": "Created" } } } },
            "/api/v1/servers/{id}/files/rename": { "post": { "tags": ["Files"], "operationId": "renameServerFile", "summary": "Rename or move file", "x-required-permissions": ["server.files.write"], "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }], "responses": { "200": { "description": "Renamed" } } } },
            "/api/v1/servers/{id}/files/compress": { "post": { "tags": ["Files"], "operationId": "compressServerFiles", "summary": "Create archive from paths", "x-required-permissions": ["server.files.write"], "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }], "responses": { "200": { "description": "Compressed" } } } },
            "/api/v1/servers/{id}/files/extract": { "post": { "tags": ["Files"], "operationId": "extractServerArchive", "summary": "Extract archive", "x-required-permissions": ["server.files.write"], "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }], "responses": { "200": { "description": "Extracted" } } } },
            "/api/v1/servers/{id}/files/download": { "get": { "tags": ["Files"], "operationId": "downloadServerFile", "summary": "Download binary file", "x-required-permissions": ["server.files.read"], "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }, { "name": "path", "in": "query", "required": true, "schema": { "type": "string" } }], "responses": { "200": { "description": "Binary bytes" } } } },
            "/api/v1/servers/{id}/files/upload": { "post": { "tags": ["Files"], "operationId": "uploadServerFile", "summary": "Upload binary file", "x-required-permissions": ["server.files.write"], "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }, { "name": "path", "in": "query", "required": true, "schema": { "type": "string" } }], "responses": { "200": { "description": "Uploaded" } } } },
            "/api/v1/servers/{id}/config/apply": { "post": { "tags": ["Servers"], "operationId": "applyServerConfig", "summary": "Patch template config files inside server volume", "x-required-permissions": ["server.config.edit"], "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }], "responses": { "200": { "description": "Patched files" } } } },
            "/api/v1/player-groups": {
                "get": { "tags": ["Players"], "operationId": "listPlayerGroups", "summary": "List own player groups (admins: all)", "x-required-permissions": ["server.console.write"], "responses": { "200": { "description": "Player groups" } } },
                "post": { "tags": ["Players"], "operationId": "createPlayerGroup", "summary": "Create a group of Minecraft players", "x-required-permissions": ["server.console.write"], "responses": { "201": { "description": "Created" } } }
            },
            "/api/v1/player-groups/{id}": {
                "put": { "tags": ["Players"], "operationId": "updatePlayerGroup", "summary": "Set name and players of a group; servers using it follow", "x-required-permissions": ["server.console.write"], "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }], "responses": { "200": { "description": "Saved" } } },
                "delete": { "tags": ["Players"], "operationId": "deletePlayerGroup", "summary": "Delete a player group", "x-required-permissions": ["server.console.write"], "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }], "responses": { "200": { "description": "Deleted" } } }
            },
            "/api/v1/servers/{id}/game-settings": {
                "get": { "tags": ["Servers"], "operationId": "getGameSettings", "summary": "Settings of the game itself, such as slots and render distance (Minecraft)", "x-required-permissions": ["server.view"], "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }], "responses": { "200": { "description": "Settings with their values and what the next start takes over" } } },
                "patch": { "tags": ["Servers"], "operationId": "updateGameSettings", "summary": "Change settings (values by key); they count from the next start", "x-required-permissions": ["server.config.edit"], "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }], "responses": { "200": { "description": "Settings" } } }
            },
            "/api/v1/servers/{id}/players": {
                "get": { "tags": ["Players"], "operationId": "getServerPlayers", "summary": "Whitelist and blacklist of a Minecraft server", "x-required-permissions": ["server.view"], "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }], "responses": { "200": { "description": "Player lists" } } },
                "patch": { "tags": ["Players"], "operationId": "updateServerPlayers", "summary": "Turn the whitelist on or off (whitelistOn)", "x-required-permissions": ["server.console.write"], "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }], "responses": { "200": { "description": "Player lists" } } }
            },
            "/api/v1/servers/{id}/players/retry": {
                "post": { "tags": ["Players"], "operationId": "retryServerPlayers", "summary": "Try names again that the game did not take", "x-required-permissions": ["server.console.write"], "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }], "responses": { "200": { "description": "Player lists" } } }
            },
            "/api/v1/servers/{id}/players/{list}": {
                "post": { "tags": ["Players"], "operationId": "addServerPlayers", "summary": "Add players to a list", "x-required-permissions": ["server.console.write"], "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }, { "name": "list", "in": "path", "required": true, "schema": { "type": "string", "enum": ["whitelist", "blacklist"] } }], "responses": { "200": { "description": "Player lists" } } }
            },
            "/api/v1/servers/{id}/players/{list}/{name}": {
                "delete": { "tags": ["Players"], "operationId": "removeServerPlayer", "summary": "Remove a player from a list", "x-required-permissions": ["server.console.write"], "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }, { "name": "list", "in": "path", "required": true, "schema": { "type": "string", "enum": ["whitelist", "blacklist"] } }, { "name": "name", "in": "path", "required": true, "schema": { "type": "string" } }], "responses": { "200": { "description": "Player lists" } } }
            },
            "/api/v1/servers/{id}/players/{list}/groups/{groupId}": {
                "put": { "tags": ["Players"], "operationId": "addServerPlayerGroup", "summary": "Use a player group on a list", "x-required-permissions": ["server.console.write"], "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }, { "name": "list", "in": "path", "required": true, "schema": { "type": "string", "enum": ["whitelist", "blacklist"] } }, { "name": "groupId", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }], "responses": { "200": { "description": "Player lists" } } },
                "delete": { "tags": ["Players"], "operationId": "removeServerPlayerGroup", "summary": "Take a player group off a list", "x-required-permissions": ["server.console.write"], "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }, { "name": "list", "in": "path", "required": true, "schema": { "type": "string", "enum": ["whitelist", "blacklist"] } }, { "name": "groupId", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }], "responses": { "200": { "description": "Player lists" } } }
            },
            "/api/v1/servers/{id}/mods": { "get": { "tags": ["Mods"], "operationId": "listServerMods", "summary": "List installed mods and plugins", "x-required-permissions": ["server.view"], "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }], "responses": { "200": { "description": "Mod list" } } } },
            "/api/v1/servers/{id}/mods/{name}": { "delete": { "tags": ["Mods"], "operationId": "deleteServerMod", "summary": "Delete a mod/plugin file", "x-required-permissions": ["server.mods.manage"], "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }, { "name": "name", "in": "path", "required": true, "schema": { "type": "string" } }], "responses": { "200": { "description": "Deleted" } } } },
            "/api/v1/servers/{id}/backups": {
                "get": { "tags": ["Backups"], "operationId": "listServerBackups", "summary": "List server snapshots/backups", "x-required-permissions": ["server.backups.manage"], "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }], "responses": { "200": { "description": "Backup list" } } },
                "post": { "tags": ["Backups"], "operationId": "createServerBackup", "summary": "Create a Longhorn VolumeSnapshot backup", "x-required-permissions": ["server.backups.manage"], "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }], "responses": { "201": { "description": "Created backup" } } }
            },
            "/api/v1/servers/{id}/backups/{backupId}": {
                "delete": { "tags": ["Backups"], "operationId": "deleteServerBackup", "summary": "Delete a backup snapshot", "x-required-permissions": ["server.backups.manage"], "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }, { "name": "backupId", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }], "responses": { "200": { "description": "Deleted" } } }
            },
            "/api/v1/servers/{id}/schedules": {
                "get": { "tags": ["Schedules"], "operationId": "listServerSchedules", "summary": "List cron schedules", "x-required-permissions": ["server.schedules.manage"], "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }], "responses": { "200": { "description": "Schedule list" } } },
                "post": { "tags": ["Schedules"], "operationId": "createServerSchedule", "summary": "Create a cron schedule", "x-required-permissions": ["server.schedules.manage"], "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }], "responses": { "201": { "description": "Created schedule" } } }
            },
            "/api/v1/servers/{id}/schedules/{scheduleId}": {
                "patch": { "tags": ["Schedules"], "operationId": "updateServerSchedule", "summary": "Update a cron schedule", "x-required-permissions": ["server.schedules.manage"], "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }, { "name": "scheduleId", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }], "responses": { "200": { "description": "Updated schedule" } } },
                "delete": { "tags": ["Schedules"], "operationId": "deleteServerSchedule", "summary": "Delete a cron schedule", "x-required-permissions": ["server.schedules.manage"], "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }, { "name": "scheduleId", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }], "responses": { "200": { "description": "Deleted" } } }
            },
            "/api/v1/servers/{id}/audit-logs": {
                "get": { "tags": ["Audit"], "operationId": "listServerAuditLogs", "summary": "List audit log entries for a server", "x-required-permissions": ["server.view"], "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }], "responses": { "200": { "description": "Audit logs" } } }
            },
            "/api/v1/servers/{id}/permissions": {
                "get": { "tags": ["Access"], "operationId": "listServerPermissions", "summary": "List per-server permission grants", "x-required-permissions": ["server.view"], "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }], "responses": { "200": { "description": "Grant list" } } },
                "post": { "tags": ["Access"], "operationId": "upsertServerPermission", "summary": "Grant per-server permissions to a user or group", "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }], "responses": { "200": { "description": "Saved grant" } } }
            },
            "/api/v1/servers/{id}/permissions/{grantId}": {
                "delete": { "tags": ["Access"], "operationId": "deleteServerPermission", "summary": "Revoke a per-server permission grant", "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }, { "name": "grantId", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }], "responses": { "200": { "description": "Deleted" } } }
            },
            "/api/v1/rbac/synced-groups": { "get": { "tags": ["RBAC"], "operationId": "listSyncedGroups", "summary": "List synced Authentik groups in PostgreSQL", "responses": { "200": { "description": "Synced groups" } } } },
            "/api/v1/rbac/users": { "get": { "tags": ["RBAC"], "operationId": "listSyncedUsers", "summary": "List synced users", "responses": { "200": { "description": "Users" } } } },
            "/api/v1/rbac/permissions": { "get": { "tags": ["RBAC"], "operationId": "listRbacPermissions", "summary": "List application permission catalog", "responses": { "200": { "description": "Permission catalog" } } } },
            "/api/v1/rbac/groups": { "get": { "tags": ["RBAC"], "operationId": "listRbacGroups", "summary": "List RBAC permission groups", "x-required-permissions": ["rbac.read"], "responses": { "200": { "description": "Groups" } } } },
            "/api/v1/rbac/groups/{name}": {
                "put": { "tags": ["RBAC"], "operationId": "upsertRbacGroup", "summary": "Create or update an RBAC permission group", "x-required-permissions": ["rbac.manage"], "parameters": [{ "name": "name", "in": "path", "required": true, "schema": { "type": "string" } }], "responses": { "200": { "description": "Updated group" } } },
                "delete": { "tags": ["RBAC"], "operationId": "deleteRbacGroup", "summary": "Delete an RBAC permission group", "x-required-permissions": ["rbac.manage"], "parameters": [{ "name": "name", "in": "path", "required": true, "schema": { "type": "string" } }], "responses": { "200": { "description": "Deleted" } } }
            }
        }
    })
}

pub async fn get_openapi(State(state): State<AppState>) -> Json<Value> {
    let public_url = state
        .config
        .server
        .public_url
        .as_ref()
        .map(ToString::to_string);
    Json(openapi_document(public_url.as_deref()))
}
