# CheenHub Agent Rules

## Project Shape

- Keep code simple first, then extend it through clear module boundaries.
- When several implementation paths are available and there is no obvious best choice, state the tradeoff and get explicit user approval before implementing.
- Prefer vertical feature modules over shared horizontal folders when adding product behavior.
- Treat feature and layer boundaries as hard design constraints. Do not move state, contracts, or behavior across those boundaries for convenience unless the user explicitly approves the boundary violation after the tradeoff is stated.
- Do not add repository/service traits, generic abstraction layers, macros, or domain entities before they solve a real problem.
- Each file should have a current purpose: startup, config, telemetry, database, HTTP shell, contracts, migrations, UI feature, or styling.
- Production source files must not exceed 500 physical lines, including blank lines and comments. Files containing only tests and their helpers are exempt. If a file exceeds this limit, decompose it along real ownership and purpose boundaries. Do not satisfy the limit by moving unrelated fragments into arbitrary files, by creating helper modules with no coherent responsibility, or by relying on formatter/linter loopholes such as intentionally unwrapped long lines.
- Do not add `#[allow(...)]`, `#![allow(...)]`, lower lint levels, or equivalent suppression merely to make warnings or Clippy pass. Remove unused code, correct visibility, or move platform-specific behavior behind the proper module boundary instead. A narrowly scoped suppression is allowed only for a demonstrated compiler/tooling limitation, requires explicit user approval, and must include an adjacent Russian comment explaining why it cannot be expressed safely in code.
- Use GUID/UUID values for persistent identifiers; expose them at API boundaries as strings only when the wire format requires it.

## Client Platform Boundaries

- Hide all platform-dependent client code behind a trait/contract, with file names that make the platform boundary explicit, such as `feature/backend.rs` for the contract, `feature/web.rs` for wasm/browser, `feature/native.rs` when needed, and `feature/unsupported.rs` for stubs.
- If client behavior has different implementations on different platforms, create an explicit platform module folder with files for the supported platforms, such as `web.rs`, `native.rs`, `desktop.rs`, `mobile.rs`, and `unsupported.rs`.
- Platform selection must stay inside those platform files. Do not use `#[cfg(target_arch = "wasm32")]`, `#[cfg(not(target_arch = "wasm32"))]`, feature-target `#[cfg(...)]`, `cfg_attr(...)`, `cfg!(...)`, or equivalent platform branching in shared modules, feature `mod.rs` files, UI components, providers, or startup code outside the platform implementation files.
- Shared client files should depend only on the platform contract or on a platform-neutral helper exported by that platform folder; they must not import `web_sys`, `js_sys`, browser-only APIs, native-only APIs, or target-gated dependencies directly.

## Dioxus State

- Prefer local component state with Dioxus signals/events.
- Prefer Dioxus-provided primitives over custom lifecycle state. For async data loading, use `use_resource` before adding manual `use_effect`/`spawn` guards such as `loaded_*` flags.
- Do not introduce global state, shared state modules, or cross-feature context providers unless several independent feature boundaries need the same state. Feature-local context for contextual render metadata is allowed under the rule below.
- Keep component props explicit and small.
- Do not add props only to pass contextual render metadata through generic UI components. Prefer a narrow Dioxus context/provider for values such as current user identity, avatar seed/color, or feature-local ambient state when several UI components need the same value.
- Keep Dioxus components isolated: a file must define exactly one `#[component]`. Helper functions are allowed, but additional components must live in separate files.
- Prefer a component instance per rendered item over reusing a component instance across multiple items.
- When UI state belongs to a specific persistent entity, such as the selected server, room, text channel, voice room, or media session, render a keyed per-entity wrapper component and keep that entity-scoped state inside it instead of passing an optional active entity through long-lived siblings.
- Avoid prop drilling multiple unrelated callbacks through UI-only components. When a child component represents a menu, toolbar, or command surface with several actions, prefer a small feature-local action enum and a single `EventHandler<Action>` prop.
- Keep action enums local to the nearest feature or component boundary that owns the resulting state changes. Do not promote them to shared modules unless multiple feature boundaries use the same action contract.
- UI components should receive the data they render and emit user intent or completed local command outcomes; parent scopes should decide how that intent changes state, opens modals, or switches views.
- Use Dioxus context/providers for state or commands shared by several independent feature boundaries, or for contextual render metadata needed by several UI components within a feature. Keep feature-local providers scoped to the owning feature. Do not introduce context only to avoid passing one or two ordinary data or callback props within a single local component tree.
- Do not use direct `web_sys`, `js_sys`, JavaScript snippets, or browser APIs without explicit approval; prefer Dioxus-provided APIs such as Dioxus storage/events.

## Client Styling

- User-facing UI must feel welcoming and complete; do not show development-only technical details, TODO text, placeholder copy, or messages that explicitly frame a page as unfinished.
- Treat every user-facing screen, including host and administrator settings, as a finished production interface. Never expose environment-variable names, internal configuration keys, database field names, value sources, implementation notes, debug explanations, or developer-facing security reassurances in UI copy.
- When an operator must take action, describe the action and its consequence in product language. Name an external provider field or protocol only when the operator must match or configure that exact external concept.
- Every UI area that waits for async data or an async action must include a loader/loading state.
- Every list that can be empty because of data, filters, sync errors, or first-run state must include a user-friendly empty state with a clear next action.
- Use Dioxus CLI Tailwind autodetection for the client.
- Keep Tailwind input files in `crates/client`; do not add root npm scripts, `package.json`, or a local `node_modules` styling pipeline.
- Do not try to start `dx serve` by default; assume the Dioxus dev server is usually already running in the background unless the user explicitly asks to start or restart it.

## Motion and Spatial Continuity

- Purposeful motion and spatial continuity are mandatory design principles throughout the entire client, across all screens, components, and supported platforms. Treat missing transitions for meaningful visual state changes as UI defects, not optional polish.
- Animate meaningful visual changes by default: appearance, disappearance, expansion, collapse, navigation, repositioning, reordering, resizing, selection, overlays, notifications, and transitions between loading, empty, error, and content states.
- Every transition must communicate what changed, where an element came from, where it went, and how the previous and next states are related. Preserve object identity, spatial relationships, and the user's mental model instead of abruptly replacing unrelated visual states.
- Animate both entrance and exit. When elements change size or position, surrounding content should move smoothly instead of jumping. Preserve the perceived connection between an interaction and its result.
- Motion must be responsive, interruptible, and reversible. Repeated interactions must not queue stale animations, block input, or leave the interface in an inconsistent state. Direct manipulation must follow the user's input without artificial delay.
- Keep motion purposeful, brief, and consistent. Prefer approximately 100–200 ms for small interactions and 200–350 ms for larger transitions, adjusting duration and easing to the distance, context, and perceived responsiveness.
- Prefer CSS transitions and animations combined with Dioxus state. Preserve existing platform boundaries and browser API restrictions. Avoid unnecessary layout work, continuous decorative animations, and new dependencies introduced solely for motion.
- Respect prefers-reduced-motion and accessibility requirements. Hidden or exiting elements must not remain unintended interaction targets. Allow immediate transitions when motion would harm accessibility, correctness, direct manipulation, or performance.
- Apply these principles when implementing, modifying, or reviewing any UI. Explicitly report missing meaningful transitions and any necessary exceptions. Do not introduce unrelated application-wide rewrites without authorization.

## Client Realtime

- Keep `crates/client/src/features/realtime` generic: connection setup, stream management, framing, generic request/send APIs, and generic inbound event subscription.
- Do not add feature-specific methods such as `send_text_message` or `load_room_history` to `RealtimeHandle`; feature modules should call generic `request`, `send_reliable`, or `send_unreliable` themselves.
- Feature-specific realtime request helpers and event decoding/filtering belong in the owning client feature, not in the generic realtime handle.

## Public API Documentation

- Every crate must include crate-level documentation.
- Every public module, type, function, trait, enum, constant, and field must have `///` documentation when it is introduced.
- Documentation must explain the purpose and contract of the API rather than merely restating its name. This also applies to `pub(crate)` APIs.
- Start `///` with a brief description, then add a blank line before explaining relevant details: input and result semantics, units of measurement, constraints, edge cases, and interaction with calling code.
- For types and enums, explain their role, where they are used, and the constraints they impose. Document the meaning of each enum variant and field unless it is clear from the overall description.
- Use `//!` to explain the module responsibility, its main contracts, and the responsibility boundaries with neighboring modules.
- Add `# Errors`, `# Panics`, and examples when the corresponding behavior exists and matters for correct API usage.
- One-line documentation is acceptable only when it fully explains the contract. Do not add repetition, invented guarantees, or boilerplate paragraphs just to increase length.
- Write new documentation comments (`//!`, `///`) and regular code comments in Russian. Keep protocol names, API names, environment variable names, type and field names unchanged; prefer established English technical terms when translation would make the meaning less precise.
- Crates use `#![warn(missing_docs)]`; warnings are acceptable during early development, but new public API should not add missing-doc warnings.
- Run `cargo fmt` and `cargo clippy --workspace --all-targets` before handing off only when the task changes Rust source, Cargo manifests, migrations, contracts, or other Rust-facing generated code. Do not run cargo commands for documentation-only, CSS-only, asset-only, or other non-Rust changes unless they are needed for the task.

## Test Organization

- Always place internal tests in a child `tests.rs`: use `foo/tests.rs` for both `foo.rs` and `foo/mod.rs`, declared with `#[cfg(test)] mod tests;`. Do not use inline test blocks, `foo_tests.rs`, or `#[path]`. Move independent groups into `tests/<behavior>.rs`, keeping module declarations in `tests.rs`; a single cohesive suite needs no scenario folder. Files containing only tests and their helpers have no line limit; split by responsibility, not file size.
- Keep tests and their dependencies within the owning feature/layer: application tests cover use cases, infrastructure tests cover stores/external adapters, and transport tests cover the protocol; platform tests stay inside platform modules. Do not expand production API visibility for tests: child modules can access private APIs of ancestors. Reserve `crates/<crate>/tests/` for the external public contract; PostgreSQL tests may stay inside infrastructure.
- Name scenario files and functions in English using `snake_case`; function names describe the action, relevant condition, and result, without `test_`, generic names, or a mandatory `given_when_then` template. One function covers one scenario; related assertions and tables of cases for one rule are acceptable if the failing case is identifiable. Separate setup, action, and assertions with blank lines; Russian comments explain only non-obvious details.
- Keep helpers in the file that uses them, suite-wide helpers in `tests/support.rs`, and helpers for external Cargo test targets in `tests/support/mod.rs`. Introduce crate-wide helpers only for recurring needs across several features, preserving their boundaries. Use simple functions and data, keeping relevant conditions visible; minor duplication is acceptable, while generic fixtures/macros/abstractions require a real need.
- Test behavior, meaningful edge cases, and errors; test private algorithms when they have independent rules, and make regression tests reproduce a specific failure. Each test owns its state and is independent of execution order. Ordinary tests run without external resources using simple test doubles; prefer controlled time for timing rules when the contract permits.
- Run tests involving external resources explicitly and separately: use `#[ignore = "..."]` with a Russian reason and required execution conditions; an unavailable resource must cause a failure rather than a successful early `return`. Resources modified by tests must be isolated test resources. Apply this standard when adding or materially changing a suite, without bulk migration of unrelated tests.

## Verification

- Before completing a task, run the narrowest relevant verification for the files and behavior changed.
- Run `cargo test --workspace --all-targets` only when the change touches functionality that has related Rust tests or affects shared Rust contracts/behavior. If the change is UI-only, styling-only, documentation-only, or otherwise has no related tests in the repo, do not run the full test suite just for ceremony.
- If relevant tests cannot be run, explain the blocker and the remaining risk before handing off. If tests are intentionally skipped because there are no related tests, say that explicitly.

## Git Commits

- Write commit messages in Conventional Commits format: `type(scope): concise summary`, for example `fix(client): reset text chat composer height after send`.
- Use a lowercase type and scope, and choose a type that matches the change, such as `feat`, `fix`, `refactor`, `docs`, `build`, `test`, or `chore`.
- Check recent commit history before committing so the message matches the repository's established style.

## Unexpected Bug Findings

- If an unrelated bug is discovered during investigation, implementation, review, or verification, always explicitly report it to the user, including its location, potential impact, and whether it was changed. Do not silently ignore it.
- Do not fix unrelated bugs without the user's authorization; keep the current task scoped to the requested changes unless the user approves expanding it.

## Handoff Summary

- After implementing changes, include a brief bullet list of all tradeoffs made during implementation and the potential consequences of each decision in the handoff summary.

## Backend

- REST is the default client-server control plane for operations outside the realtime flows described below.
- WebTransport is the primary transport for voice/media and product realtime flows, including text chat requests/events, realtime metrics, message reaction events, and typing indicators. These realtime flows must use the generic realtime APIs rather than REST.
- WebSocket is the fallback transport for product realtime flows when WebTransport is unavailable; it is not a separate primary transport. Keep feature adapters independent of the selected realtime transport. This rule does not require implementing voice/media fallback over WebSocket.
- Reaction events, typing indicators, and other future realtime features listed here are architectural examples, not authorization to implement them before explicitly requested.
- WebCodecs is reserved for browser-side audio/video processing.
- Treat WebRTC as a piece of shit and an unsuitable technology for CheenHub. Never recommend WebRTC for this project; prefer WebTransport/WebCodecs architectures or obtain explicit approval in advance for any related alternative.
- Do not implement voice rooms, authentication, WebTransport, or WebCodecs behavior until explicitly requested.
- Backend product features should use vertical layered modules when they contain real behavior: `transport` for HTTP adapters, `application` for use cases, `domain` for feature data/rules, `infrastructure` for database/external adapters, and `security` for auth/crypto primitives.
- Keep layer boundaries concrete: transport must not contain business rules or SQL, application must orchestrate behavior without HTTP response types, and infrastructure must not decide user-facing API errors.
- Do not introduce repository traits or service traits just to satisfy layering; use concrete modules/functions until multiple implementations are actually needed.
- Do not use raw SQL when SeaORM entities, SeaQuery, migration DSL, or another structured database API can express the operation clearly; reserve raw SQL for database-specific queries that the structured APIs cannot represent cleanly, and keep it isolated in infrastructure or migrations.
- In-memory infrastructure implementations for long-lived user data are only for local testing and development; keep them maximally simple, deterministic, and free of production-style indexing, caching, cleanup jobs, or database emulation unless a test explicitly requires it. This restriction does not apply to ephemeral runtime state such as active realtime room presence, where feature-scoped indexes or snapshots may be used when needed for hot-path performance.

## Backend Realtime

- Keep `crates/backend/src/realtime` transport-focused: session lifecycle, stream framing, authentication stream handling, module routing, shared stream registries/fanout, TLS, and protocol helpers only.
- Do not put product feature behavior in backend `realtime/*` modules. Feature-specific realtime adapters belong under the owning feature, such as `features/text_chat/realtime.rs`.
- A realtime feature module should expose a message handler for envelopes addressed to that module. Do not add feature-specific bind/unbind lifecycle hooks unless the user explicitly approves the extra lifecycle contract.
- Shared realtime fanout and stream registries belong in `realtime`, not in a product feature, when the mechanism can serve multiple feature modules.
- Server-scoped broadcast APIs must require an explicit server identifier and must not broadcast across all servers by default.
- Room-level or resource-level visibility checks should remain feature policy layered on top of server-scoped realtime recipient filtering.

## Logging

- Always add or update logs when implementing behavior, fixing bugs, or adding integrations; missing logs are only acceptable for purely mechanical type/style changes.
- New backend and frontend behavior must include useful logs at important lifecycle and failure points, especially connection/session lifecycle, authentication decisions, rejected requests, async task failures, and external resource setup.
- Backend logs should use `tracing`; frontend logs should use the project's existing client-side logging mechanism or the smallest appropriate wrapper when none exists.
- Logs must be structured and actionable: include stable identifiers and module/kind names when they help debugging, but never log access tokens, passwords, secrets, or full sensitive payloads.
- Configuration and integration failures must say what feature is affected and which environment variables or external resources are missing, without logging secret values.
- Do not add noisy per-message `info` logs for hot paths such as media/datagram traffic; use debug-level diagnostics for expected high-frequency events and warn/error-level logs for unexpected failures.

## Configuration

- Local configuration is loaded from `.env`.
- Keep local database credentials in `.env`; do not commit local secrets or passwords.
- Do not add Docker Compose unless explicitly requested.

If I ever call a room a channel, immediately stop execution and tell me. **THIS IS NOT ACCEPTABLE**
