#![warn(missing_docs)]
//! Database migrations for CheenHub.

mod m20260505_000001_create_auth_tables;
mod m20260505_000002_create_servers_table;
mod m20260505_000003_create_server_invites_table;
mod m20260505_000004_create_server_members_and_invite_uses_tables;
mod m20260505_000005_create_server_rooms_table;
mod m20260505_000006_create_text_messages_table;
mod m20260512_000007_add_google_oauth_tables;
mod m20260512_000008_rename_o_auth_tables;
mod m20260512_000009_allow_passwordless_users;
mod m20260512_000010_drop_password_hash_not_null;
mod m20260512_000011_create_password_reset_tokens_table;
mod m20260513_000012_add_user_nickname_updated_at;
mod m20260513_000013_create_user_nickname_history_table;
mod m20260513_000014_create_user_password_change_trace_table;
mod m20260513_000015_create_images_and_user_avatars;
mod m20260518_000016_add_server_invite_revoked_at;
mod m20260518_000017_add_server_avatar_image;
mod m20260518_000018_create_server_member_exclusions_table;
mod m20260519_000019_create_server_roles_table;
mod m20260519_000020_create_server_member_roles_table;
mod m20260519_000021_add_text_message_deleted_at;
mod m20260519_000022_add_text_message_deleted_by_user_id;
mod m20260519_000023_create_text_chat_attachments_table;
mod m20260519_000024_create_session_user_agents_table;
mod m20260630_000025_create_social_tables;
mod m20260630_000026_add_dm_read_state;
mod m20260713_000027_create_push_notifications;
mod m20260718_000028_add_dm_message_images;
mod m20260811_000029_create_legal_acceptances;
mod m20260825_000030_create_host_settings;
mod m20260829_000031_add_server_audio_bitrate;
mod m20260904_000032_create_desktop_oauth_attempts;
mod m20260908_000033_add_user_deletion;
mod m20260927_000034_create_server_room_write_roles;
mod m20260927_000035_add_server_invite_deleted_at;
mod m20261010_000036_create_host_voice_activity_samples;
mod m20261015_000037_create_host_log_settings;
mod m20261016_000038_create_host_registration_settings;
mod m20261017_000039_move_legacy_legal_acceptance;
mod m20261018_000040_add_user_kind_and_system_accounts;
mod m20261019_000041_create_text_message_pins;
mod m20261023_000042_add_text_message_edited_at;
mod m20261110_000043_create_user_privacy;
mod m20261112_000044_add_dm_call_events;
mod m20261123_000045_create_server_subscriptions;
mod m20261128_000046_create_server_layout;
mod m20261129_000047_add_text_message_reply;
#[cfg(test)]
mod tests;

pub use sea_orm_migration::prelude::*;

/// Registry for CheenHub database migrations.
pub struct Migrator;

#[async_trait::async_trait]
impl MigratorTrait for Migrator {
    fn migrations() -> Vec<Box<dyn MigrationTrait>> {
        vec![
            Box::new(m20260505_000001_create_auth_tables::Migration),
            Box::new(m20260505_000002_create_servers_table::Migration),
            Box::new(m20260505_000003_create_server_invites_table::Migration),
            Box::new(m20260505_000004_create_server_members_and_invite_uses_tables::Migration),
            Box::new(m20260505_000005_create_server_rooms_table::Migration),
            Box::new(m20260505_000006_create_text_messages_table::Migration),
            Box::new(m20260512_000007_add_google_oauth_tables::Migration),
            Box::new(m20260512_000008_rename_o_auth_tables::Migration),
            Box::new(m20260512_000009_allow_passwordless_users::Migration),
            Box::new(m20260512_000010_drop_password_hash_not_null::Migration),
            Box::new(m20260512_000011_create_password_reset_tokens_table::Migration),
            Box::new(m20260513_000012_add_user_nickname_updated_at::Migration),
            Box::new(m20260513_000013_create_user_nickname_history_table::Migration),
            Box::new(m20260513_000014_create_user_password_change_trace_table::Migration),
            Box::new(m20260513_000015_create_images_and_user_avatars::Migration),
            Box::new(m20260518_000016_add_server_invite_revoked_at::Migration),
            Box::new(m20260518_000017_add_server_avatar_image::Migration),
            Box::new(m20260518_000018_create_server_member_exclusions_table::Migration),
            Box::new(m20260519_000019_create_server_roles_table::Migration),
            Box::new(m20260519_000020_create_server_member_roles_table::Migration),
            Box::new(m20260519_000021_add_text_message_deleted_at::Migration),
            Box::new(m20260519_000022_add_text_message_deleted_by_user_id::Migration),
            Box::new(m20260519_000023_create_text_chat_attachments_table::Migration),
            Box::new(m20260519_000024_create_session_user_agents_table::Migration),
            Box::new(m20260630_000025_create_social_tables::Migration),
            Box::new(m20260630_000026_add_dm_read_state::Migration),
            Box::new(m20260713_000027_create_push_notifications::Migration),
            Box::new(m20260718_000028_add_dm_message_images::Migration),
            Box::new(m20260811_000029_create_legal_acceptances::Migration),
            Box::new(m20260825_000030_create_host_settings::Migration),
            Box::new(m20260829_000031_add_server_audio_bitrate::Migration),
            Box::new(m20260904_000032_create_desktop_oauth_attempts::Migration),
            Box::new(m20260908_000033_add_user_deletion::Migration),
            Box::new(m20260927_000034_create_server_room_write_roles::Migration),
            Box::new(m20260927_000035_add_server_invite_deleted_at::Migration),
            Box::new(m20261010_000036_create_host_voice_activity_samples::Migration),
            Box::new(m20261015_000037_create_host_log_settings::Migration),
            Box::new(m20261016_000038_create_host_registration_settings::Migration),
            Box::new(m20261017_000039_move_legacy_legal_acceptance::Migration),
            Box::new(m20261018_000040_add_user_kind_and_system_accounts::Migration),
            Box::new(m20261019_000041_create_text_message_pins::Migration),
            Box::new(m20261023_000042_add_text_message_edited_at::Migration),
            Box::new(m20261110_000043_create_user_privacy::Migration),
            Box::new(m20261112_000044_add_dm_call_events::Migration),
            Box::new(m20261123_000045_create_server_subscriptions::Migration),
            Box::new(m20261128_000046_create_server_layout::Migration),
            Box::new(m20261129_000047_add_text_message_reply::Migration),
        ]
    }
}
