//! Floating voice room controls component.

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::core::{Runtime, ScopeId};
use dioxus::prelude::*;
use futures_channel::mpsc;
use futures_util::StreamExt;

use crate::features::app::current_user::CurrentUserContext;
use crate::features::camera::{CameraHandle, CameraStatus};
use crate::features::microphone::{MicrophoneHandle, MicrophoneStatus};
use crate::features::realtime::RealtimeHandle;
use crate::features::screen_share::{
    EncodedScreenShareFrame, ScreenShareFrameCallback, ScreenShareHandle, ScreenShareStatus,
};

use super::android_output_route_button::AndroidOutputRouteButton;
use super::direct_call_state::DirectCallHandle;
use super::room_invite_picker::RoomInvitePicker;
use super::state::{
    VoiceConnectionHandle, VoiceConnectionState, VoiceRoomTarget, VoiceRoomTargetKind,
};
use super::video_streams::{ParticipantVideoFrame, ParticipantVideoHandle, ParticipantVideoSource};
use super::{microphone_uplink, realtime};

/// Renders floating controls for the active voice room.
#[component]
pub(crate) fn VoiceControls(target: VoiceRoomTarget) -> Element {
    let voice = use_context::<VoiceConnectionHandle>();
    let direct_call = use_context::<DirectCallHandle>();
    let microphone = use_context::<MicrophoneHandle>();
    let camera = use_context::<CameraHandle>();
    let screen_share = use_context::<ScreenShareHandle>();
    let realtime_handle = use_context::<RealtimeHandle>();
    let current_user_id = use_context::<CurrentUserContext>().require_user().id;
    let participant_video = use_context::<ParticipantVideoHandle>();
    let mut invite_picker_opened = use_signal(|| false);
    let state = voice.state();
    let microphone_status = microphone.status();
    let camera_status = camera.status();
    let screen_share_status = screen_share.status();
    let microphone_level = microphone.level();
    let is_active_room = state
        .active_target()
        .is_some_and(|active| active.matches(&target));
    let is_leaving = matches!(state, VoiceConnectionState::Disconnecting { .. });
    let media_controls_enabled = matches!(state, VoiceConnectionState::Connected { .. });
    let microphone_live = matches!(microphone_status, MicrophoneStatus::Live);
    let microphone_enabled = microphone.voice_enabled();
    let microphone_starting = matches!(microphone_status, MicrophoneStatus::Starting);
    let microphone_speaking = microphone_live && microphone_level.active;
    let camera_live = matches!(camera_status, CameraStatus::Live);
    let camera_starting = matches!(camera_status, CameraStatus::Starting);
    let screen_share_live = matches!(screen_share_status, ScreenShareStatus::Live);
    let screen_audio_live = screen_share.audio_track_id().is_some();
    let screen_audio_label = if screen_audio_live {
        "Со звуком"
    } else {
        "Без звука"
    };
    let screen_share_starting = matches!(screen_share_status, ScreenShareStatus::Starting);
    let microphone_level_height =
        (microphone_level.rms / microphone_level.threshold.max(0.001)).clamp(0.08, 1.0) * 100.0;
    let microphone_label = if microphone_starting {
        "Запрашиваем микрофон"
    } else if microphone_enabled {
        "Выключить микрофон"
    } else {
        "Включить микрофон"
    };
    let camera_label = match camera_status {
        CameraStatus::Idle => "Включить камеру",
        CameraStatus::Starting => "Запрашиваем камеру",
        CameraStatus::Live => "Выключить камеру",
        CameraStatus::PermissionDenied => "Доступ к камере запрещен",
        CameraStatus::Error(_) => "Камера недоступна",
    };
    let screen_share_label = match screen_share_status {
        ScreenShareStatus::Idle => "Начать демонстрацию экрана",
        ScreenShareStatus::Starting => "Запрашиваем демонстрацию экрана",
        ScreenShareStatus::Live => "Остановить демонстрацию экрана",
        ScreenShareStatus::PermissionDenied => "Доступ к экрану запрещен",
        ScreenShareStatus::Error(_) => "Демонстрация экрана недоступна",
    };
    let screen_share_aria_label = if screen_share_live {
        format!("{screen_share_label}. {screen_audio_label}")
    } else {
        screen_share_label.to_owned()
    };
    let toggle_microphone = microphone.clone();
    let toggle_microphone_voice = voice.clone();
    let toggle_camera = camera.clone();
    let toggle_screen_share = screen_share.clone();
    let leave_microphone = microphone.clone();
    let leave_camera = camera.clone();
    let leave_screen_share = screen_share.clone();
    let leave_direct_call = direct_call.clone();
    let leave_target = target.clone();
    let leave_label = if target.kind == VoiceRoomTargetKind::DirectMessage {
        "Завершить звонок"
    } else {
        "Выйти из голосовой комнаты"
    };
    let microphone_realtime_handle = realtime_handle.clone();
    let microphone_server_id = target.server_id.clone();
    let microphone_room_id = target.room_id.clone();
    let camera_realtime_handle = realtime_handle.clone();
    let camera_server_id = target.server_id.clone();
    let camera_room_id = target.room_id.clone();
    let camera_current_user_id = current_user_id.clone();
    let camera_participant_video = participant_video.clone();
    let camera_voice = voice.clone();
    let screen_voice = voice.clone();
    let screen_sender_scope = voice.state.origin_scope();
    let screen_realtime_handle = realtime_handle.clone();
    let screen_server_id = target.server_id.clone();
    let screen_room_id = target.room_id.clone();
    let screen_current_user_id = current_user_id.clone();
    let screen_participant_video = participant_video.clone();

    if !is_active_room {
        return rsx! {};
    }

    rsx! {
        div { class: "voice-floating-controls pointer-events-none absolute inset-x-0 bottom-0 z-50 flex justify-center p-5",
            if invite_picker_opened() {
                div {
                    class: "pointer-events-auto fixed inset-0 cursor-default",
                    style: "z-index: 49;",
                    "aria-label": "Закрыть выбор участников",
                    onclick: move |_| invite_picker_opened.set(false),
                }
            }
            div {
                class: "voice-controls-panel pointer-events-auto relative z-50 flex items-center gap-3 rounded-[24px] border border-zinc-800 bg-zinc-950/85 p-2 shadow-[0_18px_50px_rgba(0,0,0,0.38)] drop-shadow-[0_12px_24px_rgba(0,0,0,.28)] backdrop-blur-xl",
                onclick: move |_| invite_picker_opened.set(false),
                button {
                    r#type: "button",
                    disabled: !media_controls_enabled || microphone_starting,
                    class: if microphone_speaking {
                        "voice-control-button group relative flex h-14 w-14 items-center justify-center overflow-hidden rounded-xl border border-emerald-300/80 bg-emerald-500/20 text-emerald-50 shadow-[0_0_0_1px_rgba(52,211,153,.25),0_14px_36px_rgba(16,185,129,.22)] transition-[transform,background-color,border-color,color,box-shadow,opacity] duration-[180ms] hover:-translate-y-0.5 hover:border-emerald-300 hover:bg-emerald-500/25 active:scale-[0.96] disabled:cursor-wait disabled:opacity-60"
                    } else if microphone_live {
                        "voice-control-button group relative flex h-14 w-14 items-center justify-center rounded-xl border border-emerald-500/35 bg-emerald-500/15 text-emerald-100 transition-[transform,background-color,border-color,color,box-shadow,opacity] duration-[180ms] hover:-translate-y-0.5 hover:border-emerald-400/45 hover:bg-emerald-500/20 active:scale-[0.96] disabled:cursor-wait disabled:opacity-60"
                    } else {
                        "voice-control-button group relative flex h-14 w-14 items-center justify-center rounded-xl border border-zinc-800 bg-zinc-900/80 text-zinc-200 transition-[transform,background-color,border-color,color,box-shadow,opacity] duration-[180ms] hover:-translate-y-0.5 hover:border-zinc-700 hover:bg-zinc-900 active:scale-[0.96] disabled:cursor-wait disabled:opacity-60"
                    },
                    "aria-label": microphone_label,
                    onclick: move |_| {
                        if !media_controls_enabled {
                            return;
                        }
                        microphone_uplink::toggle(
                            toggle_microphone.clone(),
                            microphone_realtime_handle.clone(),
                            microphone_server_id.clone(),
                            microphone_room_id.clone(),
                            Some(toggle_microphone_voice.clone()),
                        );
                    },
                    span { class: "pointer-events-none absolute bottom-[calc(100%+10px)] left-1/2 -translate-x-1/2 translate-y-1 whitespace-nowrap rounded-xl border border-zinc-800 bg-zinc-950 px-3 py-1.5 text-[12px] font-medium text-zinc-200 opacity-0 transition-[opacity,transform] duration-150 group-hover:translate-y-0 group-hover:opacity-100 group-focus-visible:translate-y-0 group-focus-visible:opacity-100", "{microphone_label}" }
                    if microphone_live {
                        span {
                            class: "pointer-events-none absolute inset-x-2 bottom-2 h-1 overflow-hidden rounded-full bg-zinc-950/60",
                            span {
                                class: if microphone_speaking {
                                    "block h-full rounded-full bg-emerald-300 transition-[width] duration-100"
                                } else {
                                    "block h-full rounded-full bg-emerald-700/45 transition-[width] duration-100"
                                },
                                style: "width: {microphone_level_height}%;",
                            }
                        }
                    }
                    span { class: control_icon_class(microphone_enabled),
                        svg { class: "h-5 w-5", fill: "none", stroke: "currentColor", stroke_width: "1.9", view_box: "0 0 24 24", "aria-hidden": "true",
                            path { stroke_linecap: "round", stroke_linejoin: "round", d: "M19 11a7 7 0 0 1-14 0m7 8v3m-4 0h8m-4-18a3 3 0 0 0-3 3v4a3 3 0 1 0 6 0V7a3 3 0 0 0-3-3Z" }
                        }
                    }
                    span { class: control_icon_class(!microphone_enabled),
                        svg { class: "h-5 w-5", fill: "none", stroke: "currentColor", stroke_width: "1.9", view_box: "0 0 24 24", "aria-hidden": "true",
                            path { stroke_linecap: "round", stroke_linejoin: "round", d: "M15 9.34V7a3 3 0 0 0-5.68-1.34M9 9v2a3 3 0 0 0 5.12 2.12M19 11a7 7 0 0 1-7 7m0 0v3m0-3a7 7 0 0 1-7-7m3 10h8M3 3l18 18" }
                        }
                    }
                }
                AndroidOutputRouteButton { enabled: media_controls_enabled }
                button {
                    r#type: "button",
                    disabled: !media_controls_enabled || camera_starting,
                    class: if camera_live {
                        "voice-control-button group relative flex h-14 w-14 items-center justify-center rounded-xl border border-cyan-400/45 bg-cyan-500/15 text-cyan-100 shadow-[0_0_0_1px_rgba(34,211,238,.16),0_14px_36px_rgba(6,182,212,.14)] transition-[transform,background-color,border-color,color,box-shadow,opacity] duration-[180ms] hover:-translate-y-0.5 hover:border-cyan-300/55 hover:bg-cyan-500/20 active:scale-[0.96] disabled:cursor-wait disabled:opacity-60"
                    } else if matches!(camera_status, CameraStatus::PermissionDenied | CameraStatus::Error(_)) {
                        "voice-control-button group relative flex h-14 w-14 items-center justify-center rounded-xl border border-amber-500/35 bg-amber-500/10 text-amber-100 transition-[transform,background-color,border-color,color,box-shadow,opacity] duration-[180ms] hover:-translate-y-0.5 hover:border-amber-400/45 hover:bg-amber-500/15 active:scale-[0.96] disabled:cursor-wait disabled:opacity-60"
                    } else {
                        "voice-control-button group relative flex h-14 w-14 items-center justify-center rounded-xl border border-zinc-800 bg-zinc-900/80 text-zinc-200 transition-[transform,background-color,border-color,color,box-shadow,opacity] duration-[180ms] hover:-translate-y-0.5 hover:border-zinc-700 hover:bg-zinc-900 active:scale-[0.96] disabled:cursor-wait disabled:opacity-60"
                    },
                    "aria-label": camera_label,
                    onclick: move |_| {
                        if !media_controls_enabled {
                            return;
                        }
                        let send_realtime = camera_realtime_handle.clone();
                        let send_server_id = camera_server_id.clone();
                        let send_room_id = camera_room_id.clone();
                        let local_user_id = camera_current_user_id.clone();
                        let local_video = camera_participant_video.clone();
                        let send_voice = camera_voice.clone();
                        toggle_camera.toggle(Rc::new(move |frame| {
                            let frame_realtime = send_realtime.clone();
                            let frame_server_id = send_server_id.clone();
                            let frame_room_id = send_room_id.clone();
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
                    span { class: "pointer-events-none absolute bottom-[calc(100%+10px)] left-1/2 -translate-x-1/2 translate-y-1 whitespace-nowrap rounded-xl border border-zinc-800 bg-zinc-950 px-3 py-1.5 text-[12px] font-medium text-zinc-200 opacity-0 transition-[opacity,transform] duration-150 group-hover:translate-y-0 group-hover:opacity-100 group-focus-visible:translate-y-0 group-focus-visible:opacity-100", "{camera_label}" }
                    span { class: control_icon_class(camera_live),
                        svg { class: "h-5 w-5", fill: "none", stroke: "currentColor", stroke_width: "1.9", view_box: "0 0 24 24", "aria-hidden": "true",
                            path { stroke_linecap: "round", stroke_linejoin: "round", d: "m15 10 4.55-2.28A1 1 0 0 1 21 8.62v6.76a1 1 0 0 1-1.45.9L15 14m0-4v4m0-4a2 2 0 0 0-2-2H5a2 2 0 0 0-2 2v4a2 2 0 0 0 2 2h8a2 2 0 0 0 2-2" }
                        }
                    }
                    span { class: control_icon_class(!camera_live),
                        svg { class: "h-5 w-5", fill: "none", stroke: "currentColor", stroke_width: "1.9", view_box: "0 0 24 24", "aria-hidden": "true",
                            path { stroke_linecap: "round", stroke_linejoin: "round", d: "M3 3l18 18M15 10l4.55-2.28A1 1 0 0 1 21 8.62v6.76a1 1 0 0 1-.4.8M15 10v1.5M15 14a2 2 0 0 1-2 2H6.5M5 8h8a2 2 0 0 1 1.5.68M3 10v4a2 2 0 0 0 2 2h1" }
                        }
                    }
                }
                button {
                    r#type: "button",
                    disabled: !media_controls_enabled || screen_share_starting,
                    class: if screen_share_live {
                        "voice-control-button group relative flex h-14 w-14 items-center justify-center rounded-xl border border-sky-400/45 bg-sky-500/15 text-sky-100 shadow-[0_0_0_1px_rgba(56,189,248,.16),0_14px_36px_rgba(14,165,233,.14)] transition-[transform,background-color,border-color,color,box-shadow,opacity] duration-[180ms] hover:-translate-y-0.5 hover:border-sky-300/55 hover:bg-sky-500/20 active:scale-[0.96] disabled:cursor-wait disabled:opacity-60"
                    } else if matches!(screen_share_status, ScreenShareStatus::PermissionDenied | ScreenShareStatus::Error(_)) {
                        "voice-control-button group relative flex h-14 w-14 items-center justify-center rounded-xl border border-amber-500/35 bg-amber-500/10 text-amber-100 transition-[transform,background-color,border-color,color,box-shadow,opacity] duration-[180ms] hover:-translate-y-0.5 hover:border-amber-400/45 hover:bg-amber-500/15 active:scale-[0.96] disabled:cursor-wait disabled:opacity-60"
                    } else {
                        "voice-control-button group relative flex h-14 w-14 items-center justify-center rounded-xl border border-zinc-800 bg-zinc-900/80 text-zinc-200 transition-[transform,background-color,border-color,color,box-shadow,opacity] duration-[180ms] hover:-translate-y-0.5 hover:border-zinc-700 hover:bg-zinc-900 active:scale-[0.96] disabled:cursor-wait disabled:opacity-60"
                    },
                    "aria-label": "{screen_share_aria_label}",
                    onclick: move |_| {
                        if !media_controls_enabled {
                            return;
                        }
                        let send_frame = screen_frame_sender_callback(
                            screen_sender_scope,
                            screen_realtime_handle.clone(),
                            screen_server_id.clone(),
                            screen_room_id.clone(),
                            screen_voice.clone(),
                        );
                        let local_user_id = screen_current_user_id.clone();
                        let local_video = screen_participant_video.clone();
                        let local_room_id = screen_room_id.clone();
                        toggle_screen_share.toggle(Rc::new(move |frame| {
                            local_video.publish_frame(
                                ParticipantVideoSource::ScreenShare,
                                ParticipantVideoFrame::from_local_screen_share(
                                    local_room_id.clone(),
                                    local_user_id.clone(),
                                    frame.clone(),
                                ),
                            );
                            send_frame(frame);
                        }));
                    },
                    span { class: "pointer-events-none absolute bottom-[calc(100%+10px)] left-1/2 -translate-x-1/2 translate-y-1 whitespace-nowrap rounded-xl border border-zinc-800 bg-zinc-950 px-3 py-1.5 text-[12px] font-medium text-zinc-200 opacity-0 transition-[opacity,transform] duration-150 group-hover:translate-y-0 group-hover:opacity-100 group-focus-visible:translate-y-0 group-focus-visible:opacity-100", "{screen_share_aria_label}" }
                    span { class: control_icon_class(!screen_share_live),
                        svg { class: "h-5 w-5", fill: "none", stroke: "currentColor", stroke_width: "1.9", view_box: "0 0 24 24", "aria-hidden": "true",
                            rect { x: "3", y: "4", width: "18", height: "12", rx: "2" }
                            path { stroke_linecap: "round", stroke_linejoin: "round", d: "M8 20h8m-4-4v-9m0 0-3 3m3-3 3 3" }
                        }
                    }
                    span { class: control_icon_class(screen_share_live),
                        svg { class: "h-5 w-5", fill: "none", stroke: "currentColor", stroke_width: "1.9", view_box: "0 0 24 24", "aria-hidden": "true",
                            rect { x: "3", y: "4", width: "18", height: "12", rx: "2" }
                            rect { x: "9", y: "8", width: "6", height: "5", rx: "1" }
                            path { stroke_linecap: "round", d: "M8 20h8m-4-4v4" }
                        }
                    }
                    if screen_share_live {
                        span {
                            class: if screen_audio_live { "absolute bottom-1 right-1 flex h-4 w-4 items-center justify-center rounded-full bg-sky-300 text-sky-950 shadow-sm" } else { "absolute bottom-1 right-1 flex h-4 w-4 items-center justify-center rounded-full bg-zinc-800 text-zinc-300 shadow-sm" },
                            "aria-hidden": "true",
                            svg { class: "h-3 w-3", fill: "none", stroke: "currentColor", stroke_width: "2", view_box: "0 0 24 24",
                                path { stroke_linecap: "round", stroke_linejoin: "round", d: "M11 5 6 9H3v6h3l5 4V5Z" }
                                if screen_audio_live {
                                    path { stroke_linecap: "round", d: "M15 8a6 6 0 0 1 0 8m3-11a10 10 0 0 1 0 14" }
                                } else {
                                    path { stroke_linecap: "round", d: "m16 9 5 6m0-6-5 6" }
                                }
                            }
                        }
                    }
                }
                if target.kind == VoiceRoomTargetKind::Server {
                    RoomInvitePicker {
                        server_id: target.server_id.clone(),
                        room_id: target.room_id.clone(),
                        enabled: media_controls_enabled,
                        opened: invite_picker_opened,
                    }
                }
                button {
                    r#type: "button",
                    disabled: is_leaving,
                    class: "voice-control-button group relative flex h-14 w-14 items-center justify-center rounded-xl border border-zinc-800 bg-zinc-900/80 text-zinc-300 transition-[transform,background-color,border-color,color,box-shadow,opacity] duration-[180ms] hover:-translate-y-0.5 hover:border-red-500/30 hover:bg-red-500/10 hover:text-red-200 active:scale-[0.96] disabled:cursor-wait disabled:opacity-60",
                    "aria-label": leave_label,
                    onclick: move |_| {
                        leave_microphone.stop_voice_capture();
                        leave_camera.stop();
                        leave_screen_share.stop();
                        if !leave_direct_call.end_for_target(&leave_target) {
                            voice.leave();
                        }
                    },
                    span { class: "pointer-events-none absolute bottom-[calc(100%+10px)] left-1/2 -translate-x-1/2 translate-y-1 whitespace-nowrap rounded-xl border border-zinc-800 bg-zinc-950 px-3 py-1.5 text-[12px] font-medium text-zinc-200 opacity-0 transition-[opacity,transform] duration-150 group-hover:translate-y-0 group-hover:opacity-100 group-focus-visible:translate-y-0 group-focus-visible:opacity-100", "{leave_label}" }
                    svg { class: "h-5 w-5", fill: "none", stroke: "currentColor", stroke_width: "1.9", view_box: "0 0 24 24", "aria-hidden": "true",
                        path { stroke_linecap: "round", stroke_linejoin: "round", d: "M15.75 9V5.25A2.25 2.25 0 0 0 13.5 3h-6a2.25 2.25 0 0 0-2.25 2.25v13.5A2.25 2.25 0 0 0 7.5 21h6a2.25 2.25 0 0 0 2.25-2.25V15m3 0 3-3m0 0-3-3m3 3H9" }
                    }
                }
            }
        }
    }
}

#[derive(Default)]
struct PendingScreenFrames {
    key_frame: Option<EncodedScreenShareFrame>,
    delta_frame: Option<EncodedScreenShareFrame>,
}

impl PendingScreenFrames {
    fn push(&mut self, frame: EncodedScreenShareFrame) {
        if frame.key_frame {
            self.key_frame = Some(frame);
            self.delta_frame = None;
            return;
        }
        self.delta_frame = Some(frame);
    }

    fn take(&mut self) -> Option<EncodedScreenShareFrame> {
        self.key_frame.take().or_else(|| self.delta_frame.take())
    }
}

fn screen_frame_sender_callback(
    owner_scope: ScopeId,
    realtime: RealtimeHandle,
    server_id: String,
    room_id: String,
    voice: VoiceConnectionHandle,
) -> ScreenShareFrameCallback {
    let pending = Rc::new(RefCell::new(PendingScreenFrames::default()));
    let (wake_sender, wake_receiver) = mpsc::channel(1);
    spawn_screen_frame_sender(
        owner_scope,
        wake_receiver,
        Rc::clone(&pending),
        realtime,
        server_id,
        room_id,
        voice,
    );
    let wake_sender = RefCell::new(wake_sender);

    Rc::new(move |frame| {
        pending.borrow_mut().push(frame);
        let _ = wake_sender.borrow_mut().try_send(());
    })
}

fn spawn_screen_frame_sender(
    owner_scope: ScopeId,
    mut wake_receiver: mpsc::Receiver<()>,
    pending: Rc<RefCell<PendingScreenFrames>>,
    realtime: RealtimeHandle,
    server_id: String,
    room_id: String,
    voice: VoiceConnectionHandle,
) {
    Runtime::current().in_scope(owner_scope, || {
        spawn(async move {
            debug!(%server_id, %room_id, "screen frame sender started on voice provider scope");
            while wake_receiver.next().await.is_some() {
                loop {
                    let frame = pending.borrow_mut().take();
                    let Some(frame) = frame else {
                        break;
                    };
                    let Some(media_encoding) = voice.outbound_session_id_for(&server_id, &room_id) else {
                        break;
                    };
                    if let Err(error) = realtime::send_screen_frame(
                        &realtime,
                        &server_id,
                        &room_id,
                        frame,
                        media_encoding,
                    )
                    .await
                    {
                        warn!(
                            %error,
                            server_id = %server_id,
                            room_id = %room_id,
                            "failed to send encoded screen frame"
                        );
                        break;
                    }
                }
            }
            debug!(%server_id, %room_id, "screen frame sender stopped after capture callback closed");
        });
    });
}

fn control_icon_class(visible: bool) -> &'static str {
    if visible {
        "pointer-events-none absolute z-10 grid scale-100 place-items-center opacity-100 blur-0 transition-[transform,opacity,filter] duration-300 ease-[cubic-bezier(0.2,0,0,1)]"
    } else {
        "pointer-events-none absolute z-10 grid scale-[0.25] place-items-center opacity-0 blur-[4px] transition-[transform,opacity,filter] duration-300 ease-[cubic-bezier(0.2,0,0,1)]"
    }
}

#[cfg(test)]
mod tests;
