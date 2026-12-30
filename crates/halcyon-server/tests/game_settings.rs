//! Game settings against a real database and a pretended game. Needs a Postgres:
//! `HALCYON_TEST_DATABASE_URL=postgres://… cargo test --test game_settings -- --ignored`
#![allow(clippy::unwrap_used)]

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use axum::Router;
use axum::body::{Body, to_bytes};
use axum::extract::ConnectInfo;
use axum::http::{Method, Request, StatusCode, header};
use halcyon_core::{
    ClusterNode, Config, FileEntry, GameTemplate, PowerAction, RuntimeKind, Server,
    build_rbac_service,
};
use halcyon_runtime::{
    DriverRegistry, GameFiles, LogByteStream, LogStart, RuntimeError, ServerRuntimeState,
    WorkloadDriver,
};
use halcyon_server::{AppState, router};
use kronos_rbac::MemoryRbacStore;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt as _;
use uuid::Uuid;

#[derive(Default)]
struct World {
    running: bool,
    file: String,
    mark: String,
    ready: GameFiles,
}

impl World {
    /// What the start script does on the volume.
    fn start(&mut self) {
        self.running = true;
        if let Some(s) = &self.ready.settings
            && self.mark != s.revision.to_string()
        {
            self.mark = s.revision.to_string();
            self.file.push_str(&s.content);
        }
    }
}

struct PretendedGame(Arc<Mutex<World>>);

#[async_trait]
impl WorkloadDriver for PretendedGame {
    fn kind(&self) -> RuntimeKind {
        RuntimeKind::K8sPod
    }
    async fn ensure_server(&self, _: &Server, _: &GameTemplate) -> Result<(), RuntimeError> {
        Ok(())
    }
    async fn delete_server(&self, _: &Server) -> Result<(), RuntimeError> {
        Ok(())
    }
    async fn power_action(
        &self,
        _: &Server,
        _: &GameTemplate,
        _: PowerAction,
    ) -> Result<(), RuntimeError> {
        Ok(())
    }
    async fn get_status(&self, _: &Server) -> Result<ServerRuntimeState, RuntimeError> {
        Err(RuntimeError::NotFound(String::new()))
    }
    async fn list_nodes(&self) -> Result<Vec<ClusterNode>, RuntimeError> {
        Ok(Vec::new())
    }
    async fn stream_logs(&self, _: &Server, _: LogStart) -> Result<LogByteStream, RuntimeError> {
        Err(RuntimeError::NotFound(String::new()))
    }
    async fn send_stdin(&self, _: &Server, _: &str) -> Result<(), RuntimeError> {
        Ok(())
    }
    async fn put_game_files(&self, _: &Server, files: &GameFiles) -> Result<(), RuntimeError> {
        self.0.lock().unwrap().ready = files.clone();
        Ok(())
    }
    async fn list_files(
        &self,
        _: &Server,
        _: &GameTemplate,
        _: &str,
    ) -> Result<Vec<FileEntry>, RuntimeError> {
        Ok(Vec::new())
    }
    async fn read_file(
        &self,
        _: &Server,
        _: &GameTemplate,
        path: &str,
    ) -> Result<String, RuntimeError> {
        let w = self.0.lock().unwrap();
        if !w.running {
            return Err(RuntimeError::WorkloadNotReady(String::new()));
        }
        match path {
            "server.properties" if !w.file.is_empty() => Ok(w.file.clone()),
            ".halcyon/settings-revision" if !w.mark.is_empty() => Ok(w.mark.clone()),
            _ => Err(RuntimeError::NotFound(path.to_string())),
        }
    }
    async fn write_file(
        &self,
        _: &Server,
        _: &GameTemplate,
        _: &str,
        _: &str,
    ) -> Result<(), RuntimeError> {
        panic!("the files belong to the game")
    }
    async fn delete_file(&self, _: &Server, _: &GameTemplate, _: &str) -> Result<(), RuntimeError> {
        Ok(())
    }
    fn render_manifests_yaml(&self, _: &Server, _: &GameTemplate) -> Result<String, RuntimeError> {
        Ok(String::new())
    }
}

struct Setup {
    app: Router,
    db: PgPool,
    world: Arc<Mutex<World>>,
}

impl Setup {
    async fn new() -> Self {
        let url = std::env::var("HALCYON_TEST_DATABASE_URL").unwrap();
        let db = PgPool::connect(&url).await.unwrap();
        sqlx::migrate!("../../migrations").run(&db).await.unwrap();
        let mut cfg = Config::default();
        cfg.auth.forward_auth.enabled = true;
        cfg.auth.forward_auth.trusted_proxies = vec!["10.0.0.0/8".parse().unwrap()];
        let rbac = build_rbac_service(Arc::new(MemoryRbacStore::new()), &cfg);
        rbac.ensure_defaults().await.unwrap();
        let world = Arc::new(Mutex::new(World::default()));
        let mut drivers = DriverRegistry::new();
        drivers.register(Arc::new(PretendedGame(world.clone())));
        let auth = kronos_auth::Auth::builder(cfg.auth.clone(), &cfg.server)
            .permission_resolver(Arc::new(rbac.clone()))
            .build()
            .unwrap();
        let http = kronos_http::Server::new(cfg.effective_server_config());
        let state = AppState::new(db.clone(), Arc::new(cfg), drivers, rbac);
        let app = http.app(auth.install(router(state)));
        Self { app, db, world }
    }

    async fn call(
        &self,
        who: &str,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let group = if who == "admin" {
            "grp-halcyon-admin"
        } else {
            "grp-halcyon-access"
        };
        let mut req = Request::builder()
            .method(method)
            .uri(format!("/api/v1{path}"))
            .header("x-authentik-uid", who)
            .header("x-authentik-username", who)
            .header("x-authentik-groups", group)
            .header(header::CONTENT_TYPE, "application/json")
            .body(body.map_or_else(Body::empty, |b| Body::from(b.to_string())))
            .unwrap();
        req.extensions_mut()
            .insert(ConnectInfo(SocketAddr::from(([10, 0, 0, 5], 4000))));
        let resp = self.app.clone().oneshot(req).await.unwrap();
        let status = resp.status();
        let bytes = to_bytes(resp.into_body(), 1 << 20).await.unwrap();
        (status, serde_json::from_slice(&bytes).unwrap_or_default())
    }

    async fn ok(&self, who: &str, method: Method, path: &str, body: Option<Value>) -> Value {
        let (status, value) = self.call(who, method, path, body).await;
        assert!(status.is_success(), "{path}: {status} {value}");
        value
    }
}

fn field<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    v["fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["key"] == key)
}

#[tokio::test]
#[ignore = "needs HALCYON_TEST_DATABASE_URL"]
async fn settings_wait_for_the_next_start() {
    let s = Setup::new().await;
    s.ok("gs-owner", Method::GET, "/access", None).await;
    s.ok("gs-other", Method::GET, "/access", None).await;
    let template: GameTemplate = serde_yaml_ng::from_str(include_str!(
        "../../../examples/templates/minecraft-paper.yaml"
    ))
    .unwrap();
    let template_id: Uuid = sqlx::query_scalar(
        "INSERT INTO templates (slug, name, category, source, yaml_spec, parsed_spec) VALUES ($1, 'Paper', 'minecraft', 'native', '', $2) RETURNING id",
    )
    .bind(format!("paper-{}", Uuid::new_v4()))
    .bind(serde_json::to_value(&template).unwrap())
    .fetch_one(&s.db)
    .await
    .unwrap();
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO servers (name, slug, template_id, runtime, owner_type, owner_user_id, k8s_namespace, storage_class, storage_size_gi, status)
         SELECT 'Test', $1, $2, 'k8s-pod', 'user', id, 'games', 'game', 1, 'stopped' FROM users WHERE username = 'gs-owner' RETURNING id",
    )
    .bind(format!("test-{}", Uuid::new_v4()))
    .bind(template_id)
    .fetch_one(&s.db)
    .await
    .unwrap();
    let path = format!("/servers/{id}/game-settings");
    let get = || s.ok("gs-owner", Method::GET, &path, None);
    let set = |values: Value| {
        s.call(
            "gs-owner",
            Method::PATCH,
            &path,
            Some(json!({ "values": values })),
        )
    };

    // Never started: the common settings with their defaults.
    let v = get().await;
    assert_eq!(v["supported"], true);
    assert_eq!(v["seenAt"], Value::Null);
    assert_eq!(field(&v, "max-players").unwrap()["value"], "20");
    assert!(field(&v, "pvp").is_none());

    // Others neither see nor change them.
    let (status, _) = s.call("gs-other", Method::GET, &path, None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Wrong values and unknown settings are refused as a whole.
    for bad in [
        json!({ "max-players": "5", "view-distance": "99" }),
        json!({ "rcon.password": "x" }),
        json!({ "motd": "a\nb\nrcon.password=x" }),
    ] {
        assert_eq!(set(bad).await.0, StatusCode::BAD_REQUEST);
    }
    assert_eq!(s.world.lock().unwrap().ready, GameFiles::default());

    let (status, v) = set(json!({ "max-players": "5", "motd": "Hallo\nihr" })).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(field(&v, "max-players").unwrap()["wanted"], "5");
    let (_, v) = set(json!({ "view-distance": "12" })).await;
    assert_eq!(field(&v, "max-players").unwrap()["wanted"], "5");
    {
        let mut w = s.world.lock().unwrap();
        let ready = w.ready.settings.as_ref().unwrap();
        assert_eq!(
            ready.content,
            "max-players=5\nmotd=Hallo\\nihr\nview-distance=12\n"
        );
        assert_eq!(w.ready.icon.as_ref().unwrap().revision, None);
        w.file = "pvp=true\nrcon.password=secret\n".into();
        w.start();
    }

    // The running game has them, so nothing waits any more, and secrets stay out.
    let v = get().await;
    assert_eq!(v["live"], true);
    assert_eq!(field(&v, "max-players").unwrap()["value"], "5");
    assert!(field(&v, "max-players").unwrap().get("wanted").is_none());
    assert!(field(&v, "pvp").is_some());
    assert!(field(&v, "gamemode").is_none());
    assert!(!v.to_string().contains("secret"));

    // Back to what the game has: nothing to do. A new pack drops the old checksum.
    let (_, v) = set(json!({ "max-players": "9" })).await;
    assert_eq!(field(&v, "max-players").unwrap()["wanted"], "9");
    let (_, v) = set(json!({ "max-players": "5" })).await;
    assert!(field(&v, "max-players").unwrap().get("wanted").is_none());
    assert_eq!(s.world.lock().unwrap().ready.settings, None);
    s.world
        .lock()
        .unwrap()
        .file
        .push_str("resource-pack=\nresource-pack-sha1=abc\n");
    set(json!({ "resource-pack": "https://example.com/p.zip" })).await;
    assert_eq!(
        s.world
            .lock()
            .unwrap()
            .ready
            .settings
            .as_ref()
            .unwrap()
            .content,
        "resource-pack=https://example.com/p.zip\nresource-pack-sha1=\n"
    );

    // Off again: the last look is still there.
    s.world.lock().unwrap().running = false;
    let v = get().await;
    assert_eq!(v["live"], false);
    assert_eq!(field(&v, "max-players").unwrap()["value"], "5");
}

#[tokio::test]
#[ignore = "needs HALCYON_TEST_DATABASE_URL"]
async fn a_new_server_shows_its_name_in_the_game() {
    let s = Setup::new().await;
    let template: GameTemplate = serde_yaml_ng::from_str(include_str!(
        "../../../examples/templates/minecraft-paper.yaml"
    ))
    .unwrap();
    s.ok("admin", Method::GET, "/access", None).await;
    let template_id: Uuid = sqlx::query_scalar(
        "INSERT INTO templates (slug, name, category, source, yaml_spec, parsed_spec) VALUES ($1, 'Paper', 'minecraft', 'native', '', $2) RETURNING id",
    )
    .bind(format!("paper-{}", Uuid::new_v4()))
    .bind(serde_json::to_value(&template).unwrap())
    .fetch_one(&s.db)
    .await
    .unwrap();
    let name = format!("Grüne Insel {}", &Uuid::new_v4().to_string()[..6]);
    let made = s
        .ok(
            "admin",
            Method::POST,
            "/servers",
            Some(json!({ "name": name, "templateId": template_id, "ownerType": "user" })),
        )
        .await;
    let base = format!("/servers/{}", made["id"].as_str().unwrap());
    let path = format!("{base}/game-settings");
    let motd = || async {
        let v = s.ok("admin", Method::GET, &path, None).await;
        let f = field(&v, "motd").unwrap();
        f.get("wanted").unwrap_or(&f["value"]).clone()
    };
    let rename =
        |to: &'static str| s.ok("admin", Method::PATCH, &base, Some(json!({ "name": to })));

    assert_eq!(motd().await, json!(name));
    assert!(
        s.world
            .lock()
            .unwrap()
            .ready
            .settings
            .as_ref()
            .unwrap()
            .content
            .starts_with("motd=Gr\\u00FCne Insel ")
    );

    // It follows a new name, before the first start and while the game runs.
    rename("Second").await;
    assert_eq!(motd().await, "Second");
    s.world.lock().unwrap().start();
    assert_eq!(motd().await, "Second");
    rename("Third").await;
    assert_eq!(motd().await, "Third");
    s.world.lock().unwrap().start();

    // One somebody wrote stays, over a start and another name.
    let own = json!({ "values": { "motd": "Our island" } });
    s.ok("admin", Method::PATCH, &path, Some(own)).await;
    s.world.lock().unwrap().start();
    rename("Fourth").await;
    s.world.lock().unwrap().start();
    assert_eq!(motd().await, "Our island");
}
