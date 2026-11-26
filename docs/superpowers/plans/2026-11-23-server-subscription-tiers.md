# План внедрения уровней подписок сервера

> **Для исполнителей:** выберите режим исполнения (subagent-driven development — рекомендуется, или executing-plans) и выполняйте задачи по порядку. Шаги используют синтаксис `- [ ]` для трекинга. Реализация начинается только после подтверждения плана.

**Цель:** заменить жёсткие лимиты качества (`CAMERA_BITRATE_LIMIT`, `SCREEN_SHARE_BITRATE_LIMIT`, `VOICE_AUDIO_BITRATE_BPS`) вычисляемыми по числу активных подписок уровнями сервера. Уровень управляет максимальным битрейтом голоса, камеры и демонстрации экрана.

**Архитектура:** новый вертикальный модуль бэкенда `crates/backend/src/features/server_subscriptions/` (домен `ServerLevel`/`ServerSubscription`, in-memory и Postgres хранилища, application-use-cases, transport) поверх новых DTO в `crates/contracts`. Бэкенд вычисляет и отдаёт все лимиты; клиент больше не хранит свои копии лимитов и берёт эффектные значения из ответа на join и realtime-событий.

**Стек:** Rust, axum, SeaORM + Postgres, Dioxus, контракты в `crates/contracts`, миграции в `crates/migrations`.

**Спецификация:** [docs/superpowers/specs/2026-11-23-server-subscription-tiers-design.md](../specs/2026-11-23-server-subscription-tiers-design.md) — читайте вместе с планом.

**Коммиты:** не создавать (по требованию пользователя). Каждая задача заканчивается на этапе проверки; коммиты идут только по явному запросу.

## Глобальные ограничения

- Пороговые уровни (числовые 0–3, без имён): 0 → 0 подписок; 1 → 1+; 2 → 5+; 3 → 20+.
- Лимиты по уровням (`audio_bitrate_max_bps` / `camera_bitrate_max_bps` / `screen_share_bitrate_max_bps`):
  - 0: 32 000 / 700 000 / 1 500 000
  - 1: 48 000 / 1 200 000 / 2 500 000
  - 2: 64 000 / 2 000 000 / 4 000 000
  - 3: 96 000 / 3 000 000 / 6 000 000
- Эффективный битрейт голоса = `min(stored audio_bitrate_bps, tier max)`; сохранённое значение не трогается.
- Валидация `audio_bitrate_bps` сервера: нижняя граница 16 000 bps (`VOICE_AUDIO_BITRATE_MIN_BPS`), верхняя — предел уровня сервера.
- Клиент не вычисляет ограничения сам: только значения с бэка. Личные звонки (нет сервера) — локальные значения уровня 0 (32 000 / 700 000 / 1 500 000).
- Временный REST помечен `// TEMP:` в коде и `X-Temporary: true` в ответе; удаляется при появлении реальных подписок.
- Без реального платёжного провайдера, UI уровня и кэширования (пересчёт на лету).
- Комментарии и доки на русском; имена кода — английские; именования сценариев тестов в `snake_case`.

## Review Focus

Пять классов входных данных/сбоев, которые спецификация подразумевает, но тесты не пишут заранее. Каждый со скопированным тестом в задаче, которая владеет кодом:

1. **Запрос Tier-DTO от нестороннего сервера** — GET `/servers/{id}/tier` для сервера, где пользователя нет, должен вернуть 404 без раскрытия существования сервера. Тест: задача 4.
2. **Отмена подписки сохраняет историю; повторная подписка после отмены** — отмена ставит `status='canceled'` + `canceled_at`, строка сохраняется, счётчик пересчитывается, повторная подписка создаётся заново. Тест: задачи 2 и 5.
3. **Снижение эффектного битрейта голоса в реальном времени** — отмена/создание подписки, меняящая эффектный битрейт, должна бродкастить `server_audio_bitrate_updated` (уже существующий VoiceChat-механизм); клиент применяет `set_bitrate_bps` к живому микрофону. Тест: задачи 5 и 8.
4. **Media-допуск камеры/демонстрации экрана по границам уровня** — admission-проверка строится на пределе уровня сервера, а не на константе; при ошибке чтения — лимиты уровня 0. Тест: задача 7.
5. **Личные звонки (нет сервера)** — media-путь и join используют лимиты уровня 0 без поиска в хранилище; клиент тоже использует локальные значения уровня 0. Тест: задачи 7 и 8.

## Решения (подтверждены пользователем 2026-11-23)

- **Модуль realtime для `server_tier_changed`**: `RealtimeModule::Server` + `ServerKind::ServerTierChanged`. Цель — страница настроек сервера (`GET /servers/{id}/tier` при загрузке + живое обновление по этому событию). В отличие от голосовых комнат, участники комнаты НЕ получают `server_tier_changed`: фильтрация fanout по модулю заставит событие долетать только до Server-потоков. Отдельные live-обновления видео-лимитов в живых сессиях комнаты не определены — лимиты видео применяются при join'е комнаты (из `VoiceRoomSnapshot.limits`).
- **Default currency `'RUB'`** в таблице, если клиент не передал валюту.
- **Семантика временного REST**: пользователь создаёт/отменяет **свою** активную подписку на сервере, где состоит; менеджеры-владельцы не участвуют. Тело: `{ amount_cents, currency? }`.
- **Заголовок `X-Temporary: true`** во всех ответах временного REST.
- **Живой дроп видео-лимитов**: не определен. На `server_tier_changed` клиент только обновляет отображение уровня/лимитов на странице настроек (через GET /tier + событие). Микрофон — через `server_audio_bitrate_updated` (существующий VoiceChat-механизм, работает живой).
- **Значения уровня 0 на клиенте** (для личных звонков) как локальные константы в `features/limits.rs`.
- **Default stored `audio_bitrate_bps` сервера** = 32 000 (предел уровня 0).
- **Live-drop аудио**: только через `server_audio_bitrate_updated` (VoiceChat, существующий механизм) — эффектный битрейт голоса бродкастится при изменении уровня.

---

### Задача 1: Контракты — `ServerLimits`, DTO, realtime-событие, `VoiceRoomSnapshot.limits`

**Файлы:**
- Создать: `crates/contracts/src/server_tier.rs`
- Создать: `crates/contracts/src/server_tier/tests.rs`
- Создать: `crates/contracts/src/rest/server_subscriptions.rs`
- Изменить: `crates/contracts/src/lib.rs`, `crates/contracts/src/rest.rs`, `crates/contracts/src/realtime.rs`, `crates/contracts/src/realtime/voice_chat.rs` (только `VoiceRoomSnapshot.limits`), `crates/contracts/src/realtime/server.rs` (`ServerTierChanged` + `ServerKind::ServerTierChanged`)
- Тесты: `crates/contracts/src/server_tier/tests.rs`

**Интерфейсы:**

```rust
// crates/contracts/src/server_tier.rs
/// Лимиты качества по уровню сервера.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerLimits {
    pub audio_bitrate_max_bps: u32,
    pub camera_bitrate_max_bps: u32,
    pub screen_share_bitrate_max_bps: u32,
}

/// Ответ на GET /servers/{id}/tier и тело realtime-событий уровня сервера.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerTierResponse {
    /// Числовой уровень сервера (0–3).
    pub level: u8,
    /// Количество активных подписок.
    pub active_subscription_count: u32,
    /// Лимиты качества для данного уровня.
    pub limits: ServerLimits,
}
```

```rust
// crates/contracts/src/rest/server_subscriptions.rs
/// Тело временного POST /servers/{id}/subscriptions (удалить вместе с REST).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateServerSubscriptionRequest {
    /// Сумма в минимальных единицах.
    pub amount_cents: i64,
    /// ISO 4217; default 'RUB'.
    pub currency: Option<String>,
}
```

```rust
// crates/contracts/src/realtime/server.rs — добавить
pub struct ServerTierChanged {
    pub server_id: String,
    pub level: u8,
    pub active_subscription_count: u32,
    pub limits: ServerLimits,
}
// ServerKind: ServerTierChanged (snake_case → "server_tier_changed")
// crates/contracts/src/realtime/voice_chat.rs — добавить в VoiceRoomSnapshot
    /// Лимиты качества, актуальные на момент снимка. Отсутствие поля — старый сервер/DM.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limits: Option<ServerLimits>,
```

- [ ] **Шаг 1: Написать failing-тесты** (`crates/contracts/src/server_tier/tests.rs`):
  ```rust
  limits_roundtrip, tier_response_roundtrip, tier_changed_roundtrip,
  voice_room_snapshot_with_and_without_limits, server_tier_changed_kind_name
  ```
  ```bash
  cargo test -p cheenhub-contracts server_tier
  ```
  Ожидается: FAIL (нет модуля).
- [ ] **Шаг 2:** Реализовать `server_tier.rs`, `rest/server_subscriptions.rs` и правки в `realtime/server.rs` (`ServerKind::ServerTierChanged` + `ServerTierChanged`), `realtime/voice_chat.rs` (только `VoiceRoomSnapshot.limits`), `realtime.rs` (экспорт `ServerTierChanged` через `Server`-модуль), `rest.rs` (экспорт `CreateServerSubscriptionRequest`), `lib.rs` (`mod server_tier; pub use server_tier::{ServerLimits, ServerTierResponse};`). Все поля и типы задокументированы `///` на русском.
- [ ] **Шаг 3:** `cargo test -p cheenhub-contracts server_tier` — PASS; `cargo check -p cheenhub-contracts`.

---

### Задача 2: Миграция + домен + in-memory хранилище

**Файлы:**
- Создать: `crates/migrations/src/m20261123_000045_create_server_subscriptions.rs`
- Изменить: `crates/migrations/src/lib.rs` (регистрация в `Migrator::migrations()` после `m20261112_000044_add_dm_call_events`)
- Создать: `crates/backend/src/features/server_subscriptions/mod.rs`
- Создать: `crates/backend/src/features/server_subscriptions/domain.rs`
- Создать: `crates/backend/src/features/server_subscriptions/domain/tests.rs`
- Создать: `crates/backend/src/features/server_subscriptions/infrastructure/mod.rs`
- Создать: `crates/backend/src/features/server_subscriptions/infrastructure/entities/server_subscriptions.rs`
- Создать: `crates/backend/src/features/server_subscriptions/infrastructure/in_memory.rs`
- Создать: `crates/backend/src/features/server_subscriptions/infrastructure/in_memory/tests.rs`
- Тесты: `domain/tests.rs`, `infrastructure/in_memory/tests.rs`

**Интерфейсы:**

```rust
// infrastructure/mod.rs
#[async_trait]
pub(crate) trait ServerSubscriptionStore: Send + Sync {
    async fn count_active_subscriptions(&self, server_id: &Uuid) -> anyhow::Result<u32>;
    async fn find_active_own(&self, server_id: &Uuid, user_id: &Uuid)
        -> anyhow::Result<Option<ServerSubscription>>;
    /// Создаёт активную подписку; Err при уже существующей активной у этого пользователя.
    async fn create_active(&self, server_id: Uuid, user_id: Uuid, amount_cents: i64, currency: String)
        -> anyhow::Result<ServerSubscription>;
    /// Отменяет активную подписку; Ok(None) если активной нет. Строка сохраняется с canceled_at.
    async fn cancel_active(&self, server_id: &Uuid, user_id: &Uuid)
        -> anyhow::Result<Option<ServerSubscription>>;
}
```

```rust
// domain.rs
pub(crate) enum ServerLevel { Level0, Level1, Level2, Level3 }
impl ServerLevel {
    pub(crate) fn from_active_subscription_count(count: u32) -> Self; // 0; 1..=4; 5..=19; 20+
    pub(crate) fn limits(self) -> ServerLimits;
    pub(crate) fn as_u8(self) -> u8;
}

pub(crate) struct ServerSubscription { /* id, server_id, user_id, amount_cents, currency, status, started_at, canceled_at */ }

pub(crate) enum SubscriptionStatus { Active, Canceled }
impl SubscriptionStatus { pub(crate) fn as_str(self) -> &'static str; pub(crate) fn parse(s: &str) -> Option<Self>; }

/// Значение по умолчанию для новых серверов (предел уровня 0).
pub(crate) const DEFAULT_SERVER_AUDIO_BITRATE_BPS: u32 = 32_000;
```

```rust
// infrastructure/entities/server_subscriptions.rs
#[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
#[sea_orm(table_name = "server_subscriptions")]
pub struct Model { /* id, server_id, user_id, amount_cents, currency, status, started_at, canceled_at */ }
```

```text
Migration m20261123_000045 (DeriveMigrationName):
  server_subscriptions:
    id uuid primary key
    server_id uuid not null → servers(id) on_delete Cascade
    user_id uuid not null → users(id) on_delete Cascade
    amount_cents bigint not null
    currency string(3) not null default 'RUB'
    status string(16) not null default 'active'
    started_at timestamptz not null
    canceled_at timestamptz null
  partial unique index (server_id, user_id) WHERE status='active' (raw SQL)
```

Partial-индекс не выражается sea-orm-migration DSL (`Index::create()` не умеет `WHERE`): создаём его единственной Raw-SQL строкой через `manager.execute(Statement::from_string(DbBackend::Postgres, "CREATE UNIQUE INDEX ... WHERE status='active'"))` с комментарием в коде, почему raw SQL оправдан (граница: миграция, а не runtime-код; SeaORM-entity не участвует). Проверить существующие `manager.execute` в `crates/migrations/src/` перед реализацией — если в репозитории нет ни одного примера, реализовать по аналогии с тем, как `text_message_pins`/`dm_call_events` создают частичные индексы.

- [ ] **Шаг 1: Написать failing-тесты** — `domain/tests.rs`: пороги (0→L0, 1→L1, 4→L1, 5→L2, 19→L2, 20→L3), `limits()` проверяются точными числами 0/1/2/3, `as_u8()`, `SubscriptionStatus::parse("active"/"canceled"/"bogus")`. `in_memory/tests.rs`: пустой сервер → count 0; create → count 1 → дублирующийся create → Err; cancel → count 0 → повторный cancel → Ok(None); canceled-строка сохраняется с `canceled_at`.
  ```bash
  cargo test -p cheenhub-backend server_subscriptions
  ```
  Ожидается: FAIL.
- [ ] **Шаг 2:** Реализовать миграцию (up/down), `domain.rs` (уровень + константа), `mod.rs` (`mod domain; pub(crate) mod infrastructure; mod application; mod transport;` — минимальный каркас), entity, `infrastructure/mod.rs` (trait + `InMemoryServerSubscriptionStore`), `infrastructure/in_memory.rs`. Тело in-memory: `Mutex<Vec<ServerSubscription>>`, id — `Uuid::new_v4()`.
- [ ] **Шаг 3:** `cargo test -p cheenhub-backend server_subscriptions` — PASS; запустить `cargo test -p migrations` (если есть тесты) и `cargo check -p cheenhub-backend`.

---

### Задача 3: Postgres-хранилище

**Файлы:**
- Создать: `crates/backend/src/features/server_subscriptions/infrastructure/postgres.rs`
- Изменить: `crates/backend/src/features/server_subscriptions/infrastructure/mod.rs` (`pub(crate) use postgres::PostgresServerSubscriptionStore;`)
- Создать: `crates/backend/src/features/server_subscriptions/infrastructure/postgres/tests.rs`
- Тесты: `infrastructure/postgres/tests.rs` (`#[ignore]` — изолированная база, паттерн из `text_chat/infrastructure/tests/pins_postgres.rs`)

**Интерфейс:** Postgres-реализация trait из задачи 2. `PostgresServerSubscriptionStore::new(database: DatabaseConnection)`.

- [ ] **Шаг 1: Написать failing-тест** `#[ignore = "Нужна изолированная cheenhub_subscriptions_test с миграциями и CHEENHUB_TEST_DATABASE_URL"]`: create → count; дублирующийся create → Err (из-за partial unique index); find_active_own; cancel → count 0 → cancel → None; find_active_own после отмены → None.
- [ ] **Шаг 2:** Реализовать: `create_active` — `Model::new(...).into_active_model().insert(db)`; `count_active_subscriptions` — `count()` + фильтр `status = 'active'` + фильтр `server_id`; `find_active_own` — one с фильтрами; `cancel_active` — fetch one активного → `status='canceled'`, `canceled_at=Some(now)`, update, возврат обновлённой строки.
- [ ] **Шаг 3:** `cargo test -p cheenhub-backend server_subscriptions` — PASS; `cargo clippy --workspace --all-targets` — без новых предупреждений.

---

### Задача 4: Wiring + GET `/servers/{id}/tier`

**Файлы:**
- Изменить: `crates/backend/src/state.rs` (`subscription_store: Arc<dyn ServerSubscriptionStore>`), `crates/backend/src/main.rs` (поле в tuple `Stores` + AppState), `crates/backend/src/http/api.rs` (`.nest("/servers", server_subscriptions::routes())` после `servers::routes()`), `crates/backend/src/features/mod.rs` (`pub(crate) mod server_subscriptions;`)
- Создать: `crates/backend/src/features/server_subscriptions/application.rs`
- Создать: `crates/backend/src/features/server_subscriptions/application/tier.rs`
- Создать: `crates/backend/src/features/server_subscriptions/error.rs`
- Создать: `crates/backend/src/features/server_subscriptions/transport/mod.rs`, `transport/handlers.rs`, `transport/tests.rs`
- Изменить: `crates/backend/src/features/server_subscriptions/mod.rs` (`pub(crate) fn routes()` — `get(transport::handlers::get_tier)` на `/{server_id}/tier`)

**Интерфейсы:**

```rust
// application/tier.rs
pub(crate) async fn tier_for_server(state: &AppState, server_id: &Uuid)
    -> anyhow::Result<ServerTierResponse>;
//   count = subscription_store.count_active_subscriptions(server_id).await?
//   level = ServerLevel::from_active_subscription_count(count); limits = level.limits();

pub(crate) async fn effective_audio_bitrate_bps(state: &AppState, server_id: &Uuid, stored_audio_bitrate_bps: u32)
    -> anyhow::Result<u32>;
//   Ok(stored.min(tier_for_server(state, server_id).await?.limits.audio_bitrate_max_bps))
```

```rust
// transport/handlers.rs
// POST-хендлеры — в задаче 5; GET tier здесь.
async fn get_tier(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(server_id): Path<String>,
) -> Result<Json<ServerTierResponse>, SubscriptionError>;
// 1) token; 2) user_id = auth::application::current_user_id(state, token);
// 3) server_id = Uuid::parse_str → BadRequest при ошибке;
// 4) user_has_server_access(state, user_id, server_id) → Ok(false) → NotFound("Сервер не найден.");
// 5) Json(tier_for_server(state, &server_id).await?)
```

- [ ] **Шаг 1: Написать failing-тесты** (`transport/tests.rs`, через прямые вызовы handler/application с in-memory stores — паттерн из `features/servers/application/tests.rs`, AppState собрана в тестовом helper, не axum-сервер):
  ```rust
  get_tier_returns_level_and_limits_for_member       // 0 подписок → level 0
  get_tier_reports_active_count                     // 2 активных + 1 canceled → count 2, level 1
  get_tier_rejects_non_member                       // 404, тело не раскрывает существует ли сервер
  get_tier_rejects_bad_uuid_and_missing_auth       // BadRequest / Unauthorized
  get_tier_response_has_limits_for_level_two       // 5 подписок → limits уровня 2 (те же числа, что в домене)
  ```
- [ ] **Шаг 2:** `cargo test -p cheenhub-backend server_subscriptions` — FAIL.
- [ ] **Шаг 3:** Реализовать (application + transport + error.rs + wire-up). `SubscriptionError` (BadRequest/NotFound/Unauthorized/Conflict/Internal) + `IntoResponse` по образцу `servers/error.rs` (ApiError + status: 400/404/401/409/500). Вариант `Conflict` используется задачей 5.
- [ ] **Шаг 4:** `cargo test -p cheenhub-backend server_subscriptions` — PASS; `cargo test -p cheenhub-backend` — существующие тесты не сломаны.

---

### Задача 5: Временный REST (`POST`/`DELETE /servers/{id}/subscriptions[/me]`) + realtime-бродкасты

**Файлы:**
- Изменить: `server_subscriptions/application/subscriptions.rs` (`create_own_subscription`, `cancel_own_subscription`; `application.rs` реэкспортирует), `server_subscriptions/transport/handlers.rs`, `server_subscriptions/mod.rs` (routes), `server_subscriptions/transport/tests.rs`
- Создать: `crates/backend/src/features/server_subscriptions/realtime.rs`

**Интерфейсы:**

```rust
// application/subscriptions.rs
pub(crate) async fn create_own_subscription(state: &AppState, token: &str, server_id: String, request: CreateServerSubscriptionRequest)
    -> Result<ServerTierResponse, SubscriptionError>;
//   token → user_id; parse server_id; server = server_store.find_server → NotFound;
//   user_has_server_access → Ok(false) → NotFound;
//   валидация: amount_cents > 0 && < 10_000_000_000; currency (если есть) — 3 заглавные буквы ASCII; default 'RUB';
//   BEFORE tier + effective;
//   create_active → Err «уже есть» → Conflict (409);
//   AFTER tier + effective;
//   if before_effective != after_effective → voice_chat::application::broadcast_server_audio_bitrate(state, server_id, after_effective).await;
//   realtime::broadcast_server_tier_changed(state, server_id, &after_tier).await;
//   Ok(after_tier)

pub(crate) async fn cancel_own_subscription(state: &AppState, token: &str, server_id: String)
    -> Result<ServerTierResponse, SubscriptionError>;
//   token → user_id; parse server_id; сервер + доступ → NotFound;
//   BEFORE tier + effective;
//   cancel_active → None → NotFound("Активная подписка не найдена.");
//   AFTER tier + effective; broadcast'ы по правилам выше;
//   Ok(after_tier)

// realtime.rs
pub(crate) async fn broadcast_server_tier_changed(state: &AppState, server_id: &Uuid, tier: &ServerTierResponse);
//   servers::realtime::server_recipients(state, RealtimeModule::Server, server_id);
//   stream_ids → fanout_to_streams(RealtimeModule::Server, server_id,
//     RealtimeKind::Server(ServerKind::ServerTierChanged), &stream_ids,
//     ServerTierChanged { server_id: server_id.to_string(), level, active_subscription_count, limits })
```

- [ ] **Шаг 1: Написать failing-тесты** (`transport/tests.rs`):
  ```rust
  create_returns_tier_and_temporary_header            // POST → 200, X-Temporary: true, level/count/limits
  create_rejects_invalid_body                        // amount 0 → 400; currency "rub" → 400
  create_rejects_non_member_and_nonexistent_server   // 404
  create_twice_conflicts                             // 409 (второй POST → 409)
  cancel_returns_updated_tier_and_empty_after_last  // DELETE → уровень спадает; второй DELETE → 404
  subscription_change_broadcasts_tier_and_audio_bitrate  // spy realtime hub: бродкаст server_tier_changed + (при спаде эффектного) server_audio_bitrate_updated
  ```
- [ ] **Шаг 2:** `cargo test -p cheenhub-backend server_subscriptions` — FAIL.
- [ ] **Шаг 3:** Реализовать (routes: `post(transport::handlers::create_own_subscription)` на `/{server_id}/subscriptions` и `delete(transport::handlers::cancel_own_subscription)` на `/{server_id}/subscriptions/me`; заголовок `X-Temporary: true` в обоих хендлерах; `// TEMP:` комментарий в коде, помечающий REST как временный).
- [ ] **Шаг 4:** `cargo test -p cheenhub-backend server_subscriptions` — PASS; `cargo test -p cheenhub-backend`.

---

### Задача 6: Сервис настроек голоса — clamp к уровню сервера

**Файлы:**
- Изменить: `crates/backend/src/features/servers/application/voice_settings.rs` (и `application/tests/voice_settings.rs` рядом)

**Интерфейс:** `update_voice_settings` валидирует `audio_bitrate_bps` ∈ `[VOICE_AUDIO_BITRATE_MIN_BPS (16 000), tier.limits.audio_bitrate_max_bps]`. Ошибка BadRequest — «Битрейт должен быть в диапазоне от 16 до {tier_max/1000} кбит/с.». После сохранения — `effective = min(stored, tier max)` через `server_subscriptions::application::effective_audio_bitrate_bps`, затем `broadcast_server_audio_bitrate(state, server_id, effective)` (уже существующий вызов в том же файле).

- [ ] **Шаг 1: Написать failing-тесты** (переписать `application/tests/voice_settings.rs`):
  ```rust
  update_rejects_bitrate_above_tier_max  // level 0 (0 подписок): request 32_001 → BadRequest (не 96k!)
  update_accepts_bitrate_within_tier     // 30_000 → OK, сохранено
  ```
- [ ] **Шаг 2:** `cargo test -p cheenhub-backend voice_settings` — FAIL → реализовать → PASS.
- [ ] **Шаг 3:** Проверка `cargo test -p cheenhub-backend servers` — существующие тесты не сломаны.

---

### Задача 7: Voice chat — join и media-путь

**Файлы:**
- Изменить: `crates/backend/src/features/voice_chat/application.rs` (`join_room`), `crates/backend/src/features/voice_chat/media.rs` (`handle_room_media_frame`), `crates/backend/src/features/voice_chat/media/relay.rs` (`handle_webtransport_frame_bytes`)

**Интерфейсы:**

```rust
// application.rs (join_room), после room_snapshot + fanout_snapshot:
let tier = server_subscriptions::application::tier_for_server(state, &server_id).await?;
let effective = server_subscriptions::application::effective_audio_bitrate_bps(state, &server_id, server.audio_bitrate_bps).await?;
snapshot.audio_bitrate_bps = Some(effective);
snapshot.limits = Some(tier.limits);
```

Медиатракт читает `ServerLimits` из актуального снимка `VoicePresence`, без SQL.
При изменении тарифа очередь `ServerQualityChanges` сериализует мутацию подписки,
обновление канонических присутствий и read indexes, затем рассылку качества.
Личные звонки сохраняют уровень 0. Join и изменение качества используют одну очередь.


- [ ] **Шаг 1: Написать failing-тесты** media path (`media_policy/tests/...` — переписать существующие на числа уровня 0 как локальные проверки; добавить):
  ```rust
  camera_limit_comes_from_subscription_tier  // 1 активная → лимит 1_200_000 (не 700_000)
  screen_limit_comes_from_subscription_tier // 5 подписок → 4_000_000
  dm_target_uses_level_0_limits             // target_kind=DirectMessage → 700_000/1_500_000
  ```
- [ ] **Шаг 2:** `cargo test -p cheenhub-backend voice_chat` — FAIL → реализовать → PASS.
- [ ] **Шаг 3: Написать failing-тест join** (`features/voice_chat/application/tests/...`):
  ```rust
  join_response_carries_effective_bitrate_and_limits  // stored 64k, уровень 0 → audio_bitrate_bps=32_000, limits.audio=32_000
  ```
- [ ] **Шаг 4:** Исправить существующие тесты voice_chat, где `CAMERA_BITRATE_LIMIT`/`SCREEN_SHARE_BITRATE_LIMIT` используются как входные лимиты (в `media_policy/tests/` и `infrastructure/tests/presence.rs`) — заменяются на конструкторы `VideoBitrateLimit { source: ..., max_bitrate_bps: 700_000/1_500_000 }` или локальные `fn level_0_camera_limit()`/`level_0_screen_limit()` в `media_policy/tests/support.rs`.
- [ ] **Шаг 5:** `cargo test -p cheenhub-backend` — PASS.

---

### Задача 8: Клиент — лимиты, realtime-событие, settings UI

**Файлы:**
- Создать: `crates/client/src/features/limits.rs` (DM fallback: `DEFAULT_VOICE_AUDIO_BITRATE_BPS = 32_000`, `DEFAULT_CAMERA_BITRATE_BPS = 700_000`, `DEFAULT_SCREEN_SHARE_BITRATE_BPS = 1_500_000`)
- Изменить: `crates/client/src/features/microphone/backend.rs` (default → `DEFAULT_VOICE_AUDIO_BITRATE_BPS`)
- Изменить: `crates/client/src/features/voice_chat/state/actions.rs` (`JoinedVoiceRoom.limits: Option<ServerLimits>`; server join берёт `limits` из ответа; DM → `None`)
- Изменить: `crates/client/src/features/voice_chat/state/join.rs` (применение: `microphone.set_bitrate_bps(joined.audio_bitrate_bps)` — уже есть; при server-join передаёт `limits` в `camera.set_limits(Some(limits))` и `screen_share.set_limits(Some(limits))`; при DM — оставить локальные дефолты)
- Изменить: `crates/client/src/features/voice_chat/provider.rs` (DM fallback через `DEFAULT_VOICE_AUDIO_BITRATE_BPS` вместо `VOICE_AUDIO_BITRATE_BPS`)
- Изменить: `crates/client/src/features/camera/backend.rs` и `screen_share/backend.rs` (конфиг без констант — `CameraConfig`/`ScreenShareConfig` строятся из актуальных лимитов)
- Изменить: `crates/client/src/features/camera/provider.rs` и `screen_share/provider.rs` (`set_limits(Option<ServerLimits>)`; конфиг строится из лимитов)
- Изменить: `crates/client/src/features/screen_share/source_picker/model.rs` и `picker.rs` (без констант — конфиги из актуальных лимитов)
- Изменить: `crates/client/src/features/server_settings/voice_video_section.rs` (слайдер аудио.max = tier audio max, отображение camera/screen лимитов из уровня; GET `/servers/{id}/tier` + подписка на `server_tier_changed`)
- Изменить: `crates/client/src/features/server_settings/api.rs` (новый GET endpoint `/servers/{id}/tier` → `ServerTierResponse`)
- Изменить: `crates/client/src/features/server_settings/realtime.rs` (новый helper `subscribe_server_tier_changed` + decode по `ServerKind::ServerTierChanged`)
- Изменить: `crates/client/src/features/voice_chat/state/tests.rs` (DM fallback)
- Тесты: `features/server_settings/realtime/tests.rs` (декод-тест `server_tier_changed`), `features/voice_chat/state/tests.rs` (join + limits)

**Поведение (уточнено пользователем 2026-11-26):**
- Join сервера: `limits` из `VoiceRoomSnapshot`; микрофон — `set_bitrate_bps(joined.audio_bitrate_bps)` (уже есть); `camera.set_limits(Some(limits))`, `screen_share.set_limits(Some(limits))`.
- Join DM: `limits = None`; микрофон — `DEFAULT_VOICE_AUDIO_BITRATE_BPS`; камера/экран — локальные константы из `features/limits.rs`.
- `server_tier_changed` (Server-модуль, только страница настроек): подписка в `server_settings` — `subscribe_server_tier_changed` (server_id фильтруется по payload); клиент перерисовывает отображение уровня и лимитов из тела события. Участники голосовых комнат это событие НЕ получают (подтверждено пользователем).
- VoiceChat получает live изменения эффективного аудиобитрейта и лимитов видео. Клиент применяет их к активной сессии без rejoin; поздний join не отменяет свежие значения.
- Settings page: `GET /servers/{id}/tier` при загрузке; `subscribe_server_tier_changed` обновляет отображение. Идемпотентный watch периодически получает актуальный снимок и восстанавливается после reconnect.

**Интерфейсы:**

```rust
// features/limits.rs (новый)
pub(crate) const DEFAULT_VOICE_AUDIO_BITRATE_BPS: u32 = 32_000;
pub(crate) const DEFAULT_CAMERA_BITRATE_BPS: u32 = 700_000;
pub(crate) const DEFAULT_SCREEN_SHARE_BITRATE_BPS: u32 = 1_500_000;

// camera/backend.rs + screen_share/backend.rs — без констант
impl CameraConfig { pub(crate) fn with_limits(self, limits: Option<ServerLimits>) -> Self; }
impl ScreenShareConfig { pub(crate) fn with_limits(self, limits: Option<ServerLimits>) -> Self; }

// camera/provider.rs + screen_share/provider.rs
pub(crate) fn set_limits(&mut self, limits: Option<ServerLimits>);

// server_settings/realtime.rs (новые helper'ы)
pub(crate) fn subscribe_server_tier_changed(realtime: &RealtimeHandle, server_id: String)
    -> mpsc::UnboundedReceiver<ServerTierChanged>;
// матчит RealtimeModule::Server && RealtimeKind::Server(ServerKind::ServerTierChanged),
// фильтрует payload по server_id (строка), serde::from_value; иначе отсекает событие.
```

- [ ] **Шаг 1: Написать failing-тесты**:
  ```rust
  server_tier_changed_decode()                        // decode + server_id filter
  join_applies_limits_from_response()                 // server join → camera/screen limits; DM join → defaults
  settings_page_renders_tier_limits()                 // GET /tier → отображение уровня и лимитов
  ```
- [ ] **Шаг 2:** `cargo test -p cheenhub-client` — FAIL.
- [ ] **Шаг 3:** Реализовать по интерфейсам выше.
- [ ] **Шаг 4:** `cargo test -p cheenhub-client` — PASS; `cargo check -p cheenhub-client --target wasm32-unknown-unknown` (если валидируется в репозитории).

---

### Задача 9: Контракты — удаление старых констант

**Файлы:**
- Изменить: `crates/contracts/src/media.rs` (удалить `VOICE_AUDIO_BITRATE_BPS`, `VOICE_AUDIO_BITRATE_MAX_BPS`; оставить `VOICE_AUDIO_BITRATE_MIN_BPS = 16_000`), `crates/contracts/src/video_presets.rs` (удалить `CAMERA_BITRATE_LIMIT`, `SCREEN_SHARE_BITRATE_LIMIT`; оставить `VideoBitrateLimit` и `VideoEncodingSettings`), `crates/contracts/src/media/tests.rs` и `video_presets/tests.rs` (удалить/заменить тесты констант)
- Изменить: оставшиеся ссылки верхних слоёв (backend: `servers/infrastructure/in_memory.rs` и `postgres_system_accounts.rs` — default stored bitrate 32 000 → `server_subscriptions::domain::DEFAULT_SERVER_AUDIO_BITRATE_BPS`; `servers/application/voice_settings.rs` — только MIN; `servers/application/tests/voice_settings.rs` — новый минимум), `cargo check --workspace --all-targets`

- [ ] **Шаг 1:** grep `crates/` по `VOICE_AUDIO_BITRATE_BPS|VOICE_AUDIO_BITRATE_MAX_BPS|CAMERA_BITRATE_LIMIT|SCREEN_SHARE_BITRATE_LIMIT` — должно остаться 0 ссылок (кроме теста констант-тестов, которые удаляем).
- [ ] **Шаг 2:** Удалить константы и тесты.
- [ ] **Шаг 3:** `cargo check --workspace --all-targets` — PASS; `cargo clippy --workspace --all-targets` — без новых предупреждений.

---

### Задача 10: Финальная проверка

- [ ] **Шаг 1:** `cargo test --workspace --all-targets` — PASS (кроме `#[ignore]`-тестов Postgres).
- [ ] **Шаг 2:** `cargo clippy --workspace --all-targets` — без новых предупреждений; `cargo fmt --all` (только если изменился Rust-код).
- [ ] **Шаг 3:** Ручная проверка сценариев из Review Focus (404 без раскрытия; cancel + repeat; live audio drop; media limit drop; DM fallback).

---

## После завершения плана

Связать пользователя с созданной версией, перечислить открытые решения из этой спецификации и попросить авторизации на реализацию (subagent-driven vs native). Реализация начинается только после подтверждения.


## Дополнение после ревью 2026-11-26

- [x] Обновлять лимиты активных присутствий без повторного входа и запросов к БД на каждый медиапакет. Добавлен регрессионный тест.
- [x] Передавать лимиты по обратно совместимому контракту VoiceChat. Проверять гонку join и live-события.
- [x] Добавить обновление битрейта в контракты сессий; сохранять ручное качество отдельно от эффективного.
- [x] WebCodecs: последовательная реконфигурация с ключевым кадром и сохранением sequence.
- [x] Windows: подготовка нового FFmpeg-контекста, переключение на ключевом кадре, последовательная замена при невозможности параллельного открытия. Добавлен платформенный тест.
- [x] Android: изменение битрейта действующего MediaCodec через setParameters без замены Surface.
- [ ] Android: резервный путь при отказе setParameters; проверить возможность сохранения Surface при замене encoder.
- [x] Настройки сервера: получать снимок при регистрации watch и reconnect, без периодического опроса.
- [x] Валидировать ISO 4217; проверить известные и неизвестные коды.
- [x] Workspace tests, Clippy с запретом предупреждений, форматирование и WASM check.
- [ ] Проверить платформенные сборки Windows и Android, фактическую плавность переходов, поведение при отказах энкодеров и потерях события активной голосовой сессии.
- [ ] Проверить изоляцию других серверов и личных звонков отдельными регрессионными сценариями.

- [ ] Общая realtime-доставка: при потере надёжного конверта закрывать транспорт вне очереди данных; проверить reconnect и отсутствие отключения при потере медиадатаграммы.
