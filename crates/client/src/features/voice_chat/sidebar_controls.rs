//! Sidebar voice connection controls.

#[cfg(test)]
mod tests;

use std::rc::Rc;

use dioxus::prelude::*;

use crate::Route;
use crate::features::app::current_user::CurrentUserContext;
use crate::features::audio_playback::AudioPlaybackHandle;
use crate::features::camera::{CameraHandle, CameraStatus};
use crate::features::microphone::{MicrophoneHandle, MicrophoneStatus};
use crate::features::realtime::RealtimeHandle;
use crate::features::server_registry::ServerRegistry;

use super::direct_call_state::DirectCallHandle;
use super::state::{
    VoiceConnectionHandle, VoiceConnectionState, VoiceRoomTarget, VoiceRoomTargetKind,
};
use super::video_streams::{ParticipantVideoFrame, ParticipantVideoHandle, ParticipantVideoSource};
use super::{microphone_uplink, realtime};

/// Renders animated sidebar voice controls for the active voice connection.
#[component]
pub(crate) fn SidebarVoiceControls() -> Element {
    let navigator = use_navigator();
    let voice = use_context::<VoiceConnectionHandle>();
    let direct_call = use_context::<DirectCallHandle>();
    let microphone = use_context::<MicrophoneHandle>();
    let camera = use_context::<CameraHandle>();
    let playback = use_context::<AudioPlaybackHandle>();
    let realtime_handle = use_context::<RealtimeHandle>();
    let server_registry = use_context::<ServerRegistry>();
    let current_user_id = use_context::<CurrentUserContext>().require_user().id;
    let participant_video = use_context::<ParticipantVideoHandle>();
    let output_muted = playback.is_muted();
    let state = voice.state();
    let microphone_status = microphone.status();
    let camera_status = camera.status();
    let microphone_level = microphone.level();
    let visible = state.shows_sidebar_controls();
    let target = state.active_target();
    let room_name = target
        .as_ref()
        .map(|target| target.room_name.clone())
        .unwrap_or_else(|| "Нет активной комнаты".to_owned());
    let server_name = target
        .as_ref()
        .filter(|target| target.kind == VoiceRoomTargetKind::Server)
        .map(|target| {
            server_registry
                .name(&target.server_id)
                .unwrap_or_else(|| "Сервер".to_owned())
        });
    let status = match &state {
        VoiceConnectionState::Disconnected => "не подключен",
        VoiceConnectionState::Connecting { .. } => "подключаемся",
        VoiceConnectionState::Connected { participants, .. } => {
            if participants.len() == 1 {
                "1 участник"
            } else {
                "в голосовой комнате"
            }
        }
        VoiceConnectionState::Disconnecting { .. } => "отключаемся",
        VoiceConnectionState::Error { .. } => "нужна повторная попытка",
    };
    let media_controls_enabled = matches!(state, VoiceConnectionState::Connected { .. });
    let error = match &state {
        VoiceConnectionState::Error { message, .. } => Some(message.clone()),
        _ => None,
    };
    let microphone_live = matches!(microphone_status, MicrophoneStatus::Live);
    let microphone_enabled = microphone.voice_enabled();
    let microphone_starting = matches!(microphone_status, MicrophoneStatus::Starting);
    let microphone_speaking = microphone_live && microphone_level.active;
    let camera_live = matches!(camera_status, CameraStatus::Live);
    let camera_starting = matches!(camera_status, CameraStatus::Starting);
    let microphone_level_width =
        (microphone_level.rms / microphone_level.threshold.max(0.001)).clamp(0.08, 1.0) * 100.0;
    let microphone_label = if microphone_starting {
        "Запрашиваем микрофон"
    } else if microphone_enabled {
        "Выключить микрофон"
    } else {
        "Включить микрофон"
    };
    let output_label = if output_muted {
        "Включить звук"
    } else {
        "Отключить звук"
    };
    let camera_label = match camera_status {
        CameraStatus::Idle => "Включить камеру",
        CameraStatus::Starting => "Запрашиваем камеру",
        CameraStatus::Live => "Выключить камеру",
        CameraStatus::PermissionDenied => "Доступ к камере запрещен",
        CameraStatus::Error(_) => "Камера недоступна",
    };
    let camera_button_class = if camera_live {
        "flex min-h-12 items-center justify-center rounded-xl border border-cyan-500/35 bg-cyan-500/15 text-cyan-100 transition-[background-color,border-color,color,transform,opacity] duration-150 hover:-translate-y-px hover:border-cyan-400/45 hover:bg-cyan-500/20 active:scale-[0.96] disabled:cursor-wait disabled:opacity-60"
    } else if matches!(
        camera_status,
        CameraStatus::PermissionDenied | CameraStatus::Error(_)
    ) {
        "flex min-h-12 items-center justify-center rounded-xl border border-amber-500/25 bg-amber-500/10 text-amber-100 transition-[background-color,border-color,color,transform,opacity] duration-150 hover:-translate-y-px hover:border-amber-500/35 hover:bg-amber-500/15 active:scale-[0.96] disabled:cursor-wait disabled:opacity-60"
    } else {
        "flex min-h-12 items-center justify-center rounded-xl border border-zinc-800 bg-zinc-950/70 text-zinc-300 transition-[background-color,border-color,color,transform,opacity] duration-150 hover:-translate-y-px hover:border-zinc-700 hover:bg-zinc-900 active:scale-[0.96] disabled:cursor-wait disabled:opacity-60"
    };
    let microphone_button_class = if microphone_speaking {
        "relative flex min-h-12 items-center justify-center overflow-hidden rounded-xl border border-emerald-300/80 bg-emerald-500/20 text-emerald-50 shadow-[0_0_0_1px_rgba(52,211,153,.25),0_10px_28px_rgba(16,185,129,.20)] transition-[background-color,border-color,color,transform,box-shadow,opacity] duration-150 hover:-translate-y-px hover:border-emerald-300 hover:bg-emerald-500/25 active:scale-[0.96] disabled:cursor-wait disabled:opacity-60"
    } else if microphone_live {
        "flex min-h-12 items-center justify-center rounded-xl border border-zinc-800 bg-zinc-950/70 text-zinc-200 transition-[background-color,border-color,color,transform,opacity] duration-150 hover:-translate-y-px hover:border-zinc-700 hover:bg-zinc-900 active:scale-[0.96] disabled:cursor-wait disabled:opacity-60"
    } else {
        "flex min-h-12 items-center justify-center rounded-xl border border-red-500/25 bg-red-500/10 text-red-200 transition-[background-color,border-color,color,transform,opacity] duration-150 hover:-translate-y-px hover:border-red-500/35 hover:bg-red-500/15 active:scale-[0.96] disabled:cursor-wait disabled:opacity-60"
    };
    let output_button_class = if output_muted {
        "flex min-h-12 items-center justify-center rounded-xl border border-blue-500/30 bg-blue-500/10 text-blue-100 transition-[background-color,border-color,color,transform,opacity] duration-150 hover:-translate-y-px hover:border-blue-400/40 hover:bg-blue-500/15 active:scale-[0.96]"
    } else {
        "flex min-h-12 items-center justify-center rounded-xl border border-zinc-800 bg-zinc-950/70 text-zinc-300 transition-[background-color,border-color,color,transform,opacity] duration-150 hover:-translate-y-px hover:border-zinc-700 hover:bg-zinc-900 active:scale-[0.96]"
    };
    let toggle_microphone = microphone.clone();
    let toggle_camera = camera.clone();
    let leave_microphone = microphone.clone();
    let leave_camera = camera.clone();
    let leave_direct_call = direct_call.clone();
    let toggle_playback = playback.clone();
    let target_for_microphone = target.clone();
    let target_for_camera = target.clone();
    let leave_target = target.clone();
    let navigation_target = target.clone();
    let direct_call_target = target
        .as_ref()
        .is_some_and(|target| target.kind == VoiceRoomTargetKind::DirectMessage);
    let navigation_label = if direct_call_target {
        format!("Открыть личный диалог: {room_name}")
    } else if let Some(server_name) = server_name.as_deref() {
        format!("Открыть голосовую комнату: {room_name} — {server_name}")
    } else {
        format!("Открыть голосовую комнату: {room_name}")
    };
    let leave_label = if direct_call_target {
        "Завершить звонок"
    } else {
        "Выйти из голосового чата"
    };
    let leave_button_class = if direct_call_target {
        "flex min-h-12 items-center justify-center rounded-xl bg-red-500 text-white shadow-[0_10px_28px_rgba(239,68,68,.24)] transition-[background-color,transform,box-shadow,opacity] duration-150 hover:-translate-y-px hover:bg-red-400 active:scale-[0.96] disabled:cursor-wait disabled:opacity-60"
    } else {
        "flex min-h-12 items-center justify-center rounded-xl border border-zinc-800 bg-zinc-950 text-zinc-300 transition-[background-color,border-color,color,transform,opacity] duration-150 hover:-translate-y-px hover:border-red-500/35 hover:bg-red-500/10 hover:text-red-200 active:scale-[0.96] disabled:cursor-wait disabled:opacity-60"
    };
    let toggle_microphone_voice = voice.clone();
    let camera_realtime_handle = realtime_handle.clone();
    let camera_current_user_id = current_user_id.clone();
    let camera_participant_video = participant_video.clone();
    let camera_voice = voice.clone();

    rsx! {
        div { class: "sidebar-voice-presence", "data-sidebar-voice-open": if visible { "true" } else { "false" },
            div { class: "sidebar-voice-presence-inner relative mb-2 rounded-[20px] border border-zinc-800 bg-zinc-900/80 p-2.5",
                div { class: "mb-2 flex items-start gap-2",
                    button {
                        r#type: "button",
                        disabled: navigation_target.is_none(),
                        class: "group min-w-0 flex-1 rounded-lg px-1 py-0.5 text-left transition-colors duration-150 hover:bg-zinc-800/80 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50 disabled:cursor-default",
                        "aria-label": navigation_label,
                        onclick: move |_| {
                            let Some(target) = navigation_target.as_ref() else {
                                return;
                            };
                            info!(
                                server_id = %target.server_id,
                                room_id = %target.room_id,
                                target_kind = ?target.kind,
                                "opening active voice target from sidebar"
                            );
                            navigator.push(route_for_voice_target(target));
                        },
                        if let Some(server_name) = server_name {
                            div { class: "truncate text-[10px] text-zinc-500", "{server_name}" }
                        }
                        div { class: "truncate text-[11px] font-medium text-zinc-100", "{room_name}" }
                        div { class: "mt-0.5 flex min-w-0 items-center gap-1.5 text-[11px] text-zinc-500",
                            svg { class: "h-3.5 w-3.5 shrink-0 text-zinc-600", fill: "none", stroke: "currentColor", stroke_width: "1.9", view_box: "0 0 24 24", "aria-hidden": "true",
                                path { stroke_linecap: "round", stroke_linejoin: "round", d: "M19 11a7 7 0 0 1-14 0m7 8v3m-4 0h8m-4-18a3 3 0 0 0-3 3v4a3 3 0 1 0 6 0V7a3 3 0 0 0-3-3Z" }
                            }
                            span { class: "truncate", "{status}" }
                        }
                    }
                }
                div { class: "grid grid-cols-4 gap-2",
                    button {
                        r#type: "button",
                        disabled: !media_controls_enabled || microphone_starting || target_for_microphone.is_none(),
                        class: microphone_button_class,
                        "aria-label": microphone_label,
                        onclick: move |_| {
                            if !media_controls_enabled {
                                return;
                            }
                            let Some(target) = target_for_microphone.clone() else {
                                return;
                            };
                            microphone_uplink::toggle(
                                toggle_microphone.clone(),
                                realtime_handle.clone(),
                                target.server_id.clone(),
                                target.room_id.clone(),
                                Some(toggle_microphone_voice.clone()),
                            );
                        },
                        if microphone_enabled {
                            span {
                                class: "pointer-events-none absolute inset-x-1.5 bottom-1 h-1 overflow-hidden rounded-full bg-zinc-950/60",
                                span {
                                    class: if microphone_speaking {
                                        "block h-full rounded-full bg-emerald-300 transition-[width] duration-100"
                                    } else {
                                        "block h-full rounded-full bg-emerald-700/45 transition-[width] duration-100"
                                    },
                                    style: "width: {microphone_level_width}%;",
                                }
                            }
                            svg { class: "relative z-10 h-4 w-4", fill: "none", stroke: "currentColor", stroke_width: "1.9", view_box: "0 0 24 24", "aria-hidden": "true",
                                path { stroke_linecap: "round", stroke_linejoin: "round", d: "M19 11a7 7 0 0 1-14 0m7 8v3m-4 0h8m-4-18a3 3 0 0 0-3 3v4a3 3 0 1 0 6 0V7a3 3 0 0 0-3-3Z" }
                            }
                        } else {
                            svg { class: "h-4 w-4", fill: "none", stroke: "currentColor", stroke_width: "1.9", view_box: "0 0 24 24", "aria-hidden": "true",
                                path { stroke_linecap: "round", stroke_linejoin: "round", d: "M15 9.34V7a3 3 0 0 0-5.68-1.34M9 9v2a3 3 0 0 0 5.12 2.12M19 11a7 7 0 0 1-7 7m0 0v3m0-3a7 7 0 0 1-7-7m3 10h8M3 3l18 18" }
                            }
                        }
                    }
                    button {
                        r#type: "button",
                        class: output_button_class,
                        "aria-label": output_label,
                        onclick: {
                            let toggle_voice = voice.clone();
                            move |_| {
                                let next_muted = !toggle_playback.is_muted();
                                toggle_voice.set_output_muted(next_muted);
                            }
                        },
                        if output_muted {
                            svg { class: "h-4 w-4", fill: "none", stroke: "currentColor", stroke_width: "1.9", view_box: "0 0 24 24", "aria-hidden": "true",
                                path { stroke_linecap: "round", stroke_linejoin: "round", d: "m3 3 18 18M9.75 9.75 10.5 9v6l-2.25-2.25H5.25A1.5 1.5 0 0 1 3.75 11.25v-1.5m12.713-1.462a5.25 5.25 0 0 1 0 7.424M19.114 5.636a9 9 0 0 1 0 12.728M10.5 4.5 7.5 7.5" }
                            }
                        } else {
                            svg { class: "h-4 w-4", fill: "none", stroke: "currentColor", stroke_width: "1.9", view_box: "0 0 24 24", "aria-hidden": "true",
                                path { stroke_linecap: "round", stroke_linejoin: "round", d: "M19.114 5.636a9 9 0 0 1 0 12.728M16.463 8.288a5.25 5.25 0 0 1 0 7.424M6.75 8.25 10.5 4.5v15l-3.75-3.75H3.75A1.5 1.5 0 0 1 2.25 14.25v-4.5A1.5 1.5 0 0 1 3.75 8.25h3Z" }
                            }
                        }
                    }
                    button {
                        r#type: "button",
                        disabled: !media_controls_enabled || camera_starting || target_for_camera.is_none(),
                        class: camera_button_class,
                        "aria-label": camera_label,
                        onclick: move |_| {
                            if !media_controls_enabled {
                                return;
                            }
                            let Some(target) = target_for_camera.clone() else {
                                return;
                            };
                            let send_realtime = camera_realtime_handle.clone();
                            let local_user_id = camera_current_user_id.clone();
                            let local_video = camera_participant_video.clone();
                            let send_voice = camera_voice.clone();
                            toggle_camera.toggle(Rc::new(move |frame| {
                                let frame_realtime = send_realtime.clone();
                                let frame_server_id = target.server_id.clone();
                                let frame_room_id = target.room_id.clone();
                                let Some(media_encoding) = send_voice.outbound_session_id_for(&frame_server_id, &frame_room_id) else {
                                    return;
                                };
                                local_video.publish_frame(
                                    ParticipantVideoSource::Camera,
                                    ParticipantVideoFrame::from_local_camera(
                                        frame_room_id.clone(),
                                        local_user_id.clone(),
                                        frame.clone(),
                                    ),
                                );
                                spawn(async move {
                                    if let Err(error) = realtime::send_camera_frame(
                                        &frame_realtime,
                                        &frame_server_id,
                                        &frame_room_id,
                                        frame,
                                        media_encoding,
                                    )
                                    .await
                                    {
                                        warn!(
                                            %error,
                                            server_id = %frame_server_id,
                                            room_id = %frame_room_id,
                                            "failed to send encoded camera frame"
                                        );
                                    }
                                });
                            }));
                        },
                        if camera_live {
                            svg { class: "h-4 w-4", fill: "none", stroke: "currentColor", stroke_width: "1.9", view_box: "0 0 24 24", "aria-hidden": "true",
                                path { stroke_linecap: "round", stroke_linejoin: "round", d: "m15 10 4.55-2.28A1 1 0 0 1 21 8.62v6.76a1 1 0 0 1-1.45.9L15 14m0-4v4m0-4a2 2 0 0 0-2-2H5a2 2 0 0 0-2 2v4a2 2 0 0 0 2 2h8a2 2 0 0 0 2-2" }
                            }
                        } else {
                            svg { class: "h-4 w-4", fill: "none", stroke: "currentColor", stroke_width: "1.9", view_box: "0 0 24 24", "aria-hidden": "true",
                                path { stroke_linecap: "round", stroke_linejoin: "round", d: "M3 3l18 18M15 10l4.55-2.28A1 1 0 0 1 21 8.62v6.76a1 1 0 0 1-.4.8M15 10v1.5M15 14a2 2 0 0 1-2 2H6.5M5 8h8a2 2 0 0 1 1.5.68M3 10v4a2 2 0 0 0 2 2h1" }
                            }
                        }
                    }
                    button {
                        r#type: "button",
                        disabled: matches!(state, VoiceConnectionState::Disconnecting { .. }),
                        class: leave_button_class,
                        "aria-label": leave_label,
                        onclick: move |_| {
                            leave_microphone.stop_voice_capture();
                            leave_camera.stop();
                            if !leave_target
                                .as_ref()
                                .is_some_and(|target| leave_direct_call.end_for_target(target))
                            {
                                voice.leave();
                            }
                        },
                        svg { class: "h-4 w-4", fill: "none", stroke: "currentColor", stroke_width: "1.9", view_box: "0 0 24 24", "aria-hidden": "true",
                            if direct_call_target {
                                path { stroke_linecap: "round", stroke_linejoin: "round", d: "M6.6 10.8a8.3 8.3 0 0 1 10.8 0l1.7-1.7a1.5 1.5 0 0 1 2.1 0l.7.7a1.5 1.5 0 0 1 0 2.1l-2.3 2.3a2 2 0 0 1-2.2.4l-2.1-1a8.2 8.2 0 0 0-6.6 0l-2.1 1a2 2 0 0 1-2.2-.4l-2.3-2.3a1.5 1.5 0 0 1 0-2.1l.7-.7a1.5 1.5 0 0 1 2.1 0l1.7 1.7Z" }
                            } else {
                                path { stroke_linecap: "round", stroke_linejoin: "round", d: "M15.75 9V5.25A2.25 2.25 0 0 0 13.5 3h-6a2.25 2.25 0 0 0-2.25 2.25v13.5A2.25 2.25 0 0 0 7.5 21h6a2.25 2.25 0 0 0 2.25-2.25V15m3 0 3-3m0 0-3-3m3 3H9" }
                            }
                        }
                    }
                }
                if let Some(error) = error {
                    p { class: "mt-2 rounded-xl border border-red-500/20 bg-red-500/10 px-3 py-2 text-[11px] leading-4 text-red-200", "{error}" }
                }
            }
        }
    }
}

fn route_for_voice_target(target: &VoiceRoomTarget) -> Route {
    match target.kind {
        VoiceRoomTargetKind::Server => Route::AppServerRoom {
            server_id: target.server_id.clone(),
            room_id: target.room_id.clone(),
        },
        VoiceRoomTargetKind::DirectMessage => Route::AppDirectMessage {
            conversation_id: target.server_id.clone(),
        },
    }
}
