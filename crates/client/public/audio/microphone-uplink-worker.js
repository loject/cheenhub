import { recordPcmInputProfile, emitSendProfile } from "./microphone-uplink-diagnostics.js?v=1";

const TRANSPORT_WEBTRANSPORT = "webtransport";
const TRANSPORT_WEBSOCKET = "websocket";
const MAX_ENCODER_QUEUE_FRAMES = 32;
const MAX_WEBSOCKET_BUFFERED_BYTES = 64 * 1024;
const WARNING_INTERVAL_MS = 5_000;
const LEVEL_INTERVAL_MS = 50;

let active = null;

self.onmessage = (event) => {
  const message = event.data || {};
  if (message.kind === "start") {
    void start(message).catch((error) => post("error", { message: errorMessage(error) }));
  } else if (message.kind === "set-bitrate") {
    try {
      setBitrate(message.bitrateBps);
    } catch (error) {
      failActive(`microphone bitrate update failed: ${errorMessage(error)}`);
    }
  } else if (message.kind === "set-activation") {
    if (active) {
      active.processor.set_activation_config(message.activationMode, message.vadThreshold, message.neuralThreshold, message.vadActivationDelayUs, message.vadReleaseDelayUs);
      post("status", { message: "microphone activation updated" });
    }
  } else if (message.kind === "set-denoise") {
    try {
      if (!active || active.closed) throw new Error("microphone session stopped");
      active.processor.set_denoise_enabled(Boolean(message.denoiseEnabled));
      active.denoiseRevision = message.denoiseRevision;
      post("denoise-applied", { denoiseRevision: message.denoiseRevision });
    } catch (error) {
      post("denoise-rejected", { denoiseRevision: message.denoiseRevision, message: errorMessage(error) });
    }
  } else if (message.kind === "set-input-gain") {
    setInputGain(message.inputGain);
  } else if (message.kind === "stop") {
    void stopActive();
  }
};

async function start(config) {
  await stopActive();
  validateStartConfig(config);
  post("status", { message: "starting microphone uplink worker" });
  let transport = null;
  try {
    const wasm = await import(config.wasmBindgenUrl);
    await wasm.default({ module_or_path: config.wasmUrl });
    if (wasm.microphone_worker_abi_version() < 12) {
      throw new Error("microphone worker wasm ABI is too old");
    }

    const processor = new wasm.MicrophoneWorkerProcessor(
      config.sampleRateHz,
      config.channels,
      config.activationMode,
      config.vadThreshold,
      config.vadActivationDelayUs,
      config.vadReleaseDelayUs,
      config.inputGain,
      config.roomId,
      config.senderSessionId,
    );
    processor.set_activation_config(config.activationMode, config.vadThreshold, config.neuralThreshold, config.vadActivationDelayUs, config.vadReleaseDelayUs);
    processor.set_denoise_enabled(Boolean(config.denoiseEnabled));
    transport = await connectRealtime(config, wasm);
    const encoder = createEncoder(config, processor, transport);
    active = {
      port: config.workletPort,
      encoder,
      processor,
      transport,
      sampleRateHz: config.sampleRateHz,
      frameDurationUs: config.frameDurationUs ?? 20_000,
      denoiseRevision: config.denoiseRevision,
      bitrateBps: config.bitrateBps,
      lastLevelMs: 0,
      lastLevelActive: false,
      sendPending: false,
      sendStartedAtMs: 0,
      sendCount: 0,
      sendCompletedCount: 0,
      sendBlockedCount: 0,
      sendPendingBlockedCount: 0,
      sendBackpressureBlockedCount: 0,
      sendProfileWindowStartMs: performance.now(),
      sendProfileSendCount: 0,
      sendProfileCompletedCount: 0,
      sendProfileBlockedCount: 0,
      sendProfilePendingBlockedCount: 0,
      sendProfileBackpressureBlockedCount: 0,
      sendProfileWaitTotalMs: 0,
      sendProfileWaitMaxMs: 0,
      droppedPcm: 0,
      droppedEncoded: 0,
      lastWarningMs: 0,
      diagnosticsEnabled: Boolean(config.diagnosticsEnabled),
      receivedPcmChunks: 0,
      receivedPcmFrames: 0,
      pcmProfileChunks: 0,
      pcmProfileFrames: 0,
      pcmProfileWindowStartMs: 0,
      closed: false,
    };
    active.port.onmessage = (event) => handleWorkletMessage(event.data, active);
    active.port.start();
    active.port.postMessage({ kind: "enable-backpressure" });
    post("ready", { transport: transport.kind });
    post("status", { message: "microphone uplink worker started", transport: transport.kind });
  } catch (error) {
    config.workletPort.close();
    if (transport) await transport.close();
    throw error;
  }
}

async function stopActive() {
  const current = active;
  active = null;
  if (!current || current.closed) {
    return;
  }
  current.closed = true;
  current.port.onmessage = null;
  current.port.close();
  try {
    current.encoder.reset();
    current.encoder.close();
  } catch (error) {
    post("warning", { message: "failed to close microphone worker encoder", detail: errorMessage(error) });
  }
  await current.transport.close();
  post("status", { message: "microphone uplink worker stopped" });
}

function setBitrate(value) {
  const current = active;
  const bitrateBps = Math.max(6_000, Math.floor(Number(value) || 0));
  if (!current || bitrateBps === current.bitrateBps) {
    return;
  }
  current.encoder.configure(encoderConfig(current.sampleRateHz, 1, bitrateBps, current.frameDurationUs));
  current.bitrateBps = bitrateBps;
}

function setInputGain(value) {
  const current = active;
  const inputGain = Math.min(2, Math.max(0, Number(value) || 0));
  if (!current) {
    return;
  }
  current.processor.set_input_gain(inputGain);
}

function createEncoder(config, processor, transport) {
  const encoder = new AudioEncoder({
    output: (chunk) => handleEncodedChunk(chunk, processor, transport),
    error: (error) => failActive(`microphone worker encoder failed: ${errorMessage(error)}`),
  });
  encoder.configure(encoderConfig(config.sampleRateHz, config.channels, config.bitrateBps, config.frameDurationUs));
  return encoder;
}

function encoderConfig(sampleRateHz, channels, bitrateBps, frameDurationUs = 20_000) {
  return {
    codec: "opus",
    sampleRate: sampleRateHz,
    numberOfChannels: channels,
    bitrate: bitrateBps,
    opus: {
      useinbandfec: true,
      usedtx: true,
      application: "voip",
      frameDuration: frameDurationUs,
    },
  };
}

function handleWorkletMessage(data, current) {
  if (current.closed) {
    return;
  }

  if (data?.kind === "overrun") {
    post("warning", {
      message: "microphone worklet dropped PCM while uplink worker was busy",
      droppedPcm: data.droppedChunks,
      inFlightChunks: data.inFlightChunks,
    });
    return;
  }

  if (data?.kind === "profile") {
    if (current.diagnosticsEnabled) {
      self.postMessage({ ...data, kind: "worklet-profile" });
    }
    return;
  }

  const samples = data?.samples;
  if (!(samples instanceof Float32Array) || samples.length === 0) {
    return;
  }

  try {
    const timestampUs = Math.max(0, Math.floor(Number(data.timestampUs) || 0));
    const nowMs = Date.now();

    recordPcmInputProfile(current, samples.length, nowMs, post);

    if (current.encoder.encodeQueueSize >= MAX_ENCODER_QUEUE_FRAMES) {
      current.droppedPcm += 1;
      warnAboutDrops(current, "encoder_queue");
      return;
    }

    const processed = current.processor.process_pcm(samples, timestampUs);
    if (processed.denoiseFailed) post("denoise-failed", { denoiseRevision: current.denoiseRevision });
    emitLevel(current, processed, nowMs);
    if (!processed.active || !(processed.samples instanceof Float32Array)) {
      return;
    }
    const audio = new AudioData({
      format: "f32-planar",
      sampleRate: current.sampleRateHz,
      numberOfFrames: processed.samples.length,
      numberOfChannels: 1,
      timestamp: processed.timestampUs,
      data: processed.samples,
    });
    current.encoder.encode(audio);
    audio.close();
  } catch (error) {
    post("warning", { message: "failed to process microphone worker chunk", detail: errorMessage(error) });
  } finally {
    // Подтверждаем и обработанный, и пропущенный PCM, чтобы захват мог продолжиться.
    try {
      current.port.postMessage({ kind: "pcm-consumed" });
    } catch (error) {
      post("warning", { message: "failed to acknowledge microphone PCM", detail: errorMessage(error) });
    }
  }
}

function emitLevel(current, processed, nowMs) {
  if (
    processed.active === current.lastLevelActive &&
    nowMs - current.lastLevelMs < LEVEL_INTERVAL_MS
  ) {
    return;
  }
  current.lastLevelMs = nowMs;
  current.lastLevelActive = processed.active;
  post("level", {
    rms: processed.rms,
    active: processed.active,
    threshold: processed.threshold,
    source: processed.source,
    timestampUs: processed.timestampUs,
  });
}

function handleEncodedChunk(chunk, processor, transport) {
  const current = active;
  if (!current || current.closed) {
    return;
  }
  const nowMs = performance.now();
  const sendPending = current.sendPending;
  const canSend = transport.canSend();
  if (sendPending || !canSend) {
    current.sendBlockedCount += 1;
    current.sendProfileBlockedCount += 1;
    if (sendPending) {
      current.sendPendingBlockedCount += 1;
      current.sendProfilePendingBlockedCount += 1;
    }
    if (!canSend) {
      current.sendBackpressureBlockedCount += 1;
      current.sendProfileBackpressureBlockedCount += 1;
    }
    emitSendProfile(current, nowMs, post);
    current.droppedEncoded += 1;
    warnAboutDrops(current, sendPending ? "send_pending" : "transport_backpressure");
    return;
  }
  try {
    const payload = new Uint8Array(chunk.byteLength);
    chunk.copyTo(payload);
    const datagram = processor.voice_datagram(
      payload,
      Math.max(0, Number(chunk.timestamp) || 0),
      Math.max(0, Number(chunk.duration) || 0),
    );
    const sendStartedAtMs = performance.now();
    current.sendPending = true;
    current.sendStartedAtMs = sendStartedAtMs;
    current.sendCount += 1;
    current.sendProfileSendCount += 1;
    void transport.send(datagram)
      .then(() => {
        const completedAtMs = performance.now();
        const waitMs = Math.max(0, completedAtMs - sendStartedAtMs);
        current.sendCompletedCount += 1;
        current.sendProfileCompletedCount += 1;
        current.sendProfileWaitTotalMs += waitMs;
        current.sendProfileWaitMaxMs = Math.max(current.sendProfileWaitMaxMs, waitMs);
      })
      .catch((error) => {
        failActive("microphone worker media send failed", errorMessage(error));
      })
      .finally(() => {
        if (active === current) {
          current.sendPending = false;
          current.sendStartedAtMs = 0;
          emitSendProfile(current, performance.now());
        }
      });
  } catch (error) {
    post("warning", { message: "failed to encode microphone media datagram", detail: errorMessage(error) });
  }
}

function warnAboutDrops(current, dropReason) {
  const nowMs = Date.now();
  if (current.lastWarningMs && nowMs - current.lastWarningMs < WARNING_INTERVAL_MS) {
    return;
  }
  current.lastWarningMs = nowMs;
  post("warning", {
    message: `microphone worker dropped uplink audio (${dropReason})`,
    dropReason,
    droppedPcm: current.droppedPcm,
    droppedEncoded: current.droppedEncoded,
    encoderQueueSize: current.encoder.encodeQueueSize,
  });
  current.droppedPcm = 0;
  current.droppedEncoded = 0;
}

async function connectRealtime(config, wasm) {
  try {
    return await connectWebTransport(config, wasm);
  } catch (webtransportError) {
    post("warning", {
      message: "microphone worker WebTransport failed; trying WebSocket fallback",
      detail: errorMessage(webtransportError),
    });
    return connectWebSocket(config, wasm);
  }
}

async function connectWebTransport(config, wasm) {
  const options = {};
  if (config.realtimeCertSha256) {
    options.serverCertificateHashes = [{ algorithm: "sha-256", value: hexToBytes(config.realtimeCertSha256) }];
  }
  const session = new WebTransport(config.realtimeUrl, options);
  try {
    await session.ready;
    const control = await session.createBidirectionalStream();
    const controlWriter = control.writable.getWriter();
    const controlReader = createFrameReader(control.readable.getReader());
    await controlWriter.write(wasm.microphone_worker_authenticate_webtransport_frame(config.accessToken));
    verifyEnvelope(await controlReader.readFrame(), "control", "authenticated");
    // Сервер закрепляет первый поток за Control; привязка uplink требует отдельного потока VoiceChat.
    const voice = await session.createBidirectionalStream();
    const voiceWriter = voice.writable.getWriter();
    const voiceReader = createFrameReader(voice.readable.getReader());
    await voiceWriter.write(wasm.microphone_worker_bind_uplink_webtransport_frame(config.uplinkGrant));
    verifyEnvelope(await voiceReader.readFrame(), "voice_chat", "microphone_uplink_bound");
    const datagramWriter = session.datagrams.writable.getWriter();
    return {
      kind: TRANSPORT_WEBTRANSPORT,
      canSend: () => (datagramWriter.desiredSize ?? 1) > 0,
      send: (bytes) => datagramWriter.write(bytes),
      close: async () => session.close(),
    };
  } catch (error) {
    session.close();
    throw error;
  }
}

async function connectWebSocket(config, wasm) {
  const socket = new WebSocket(config.realtimeWebsocketUrl);
  socket.binaryType = "arraybuffer";
  try {
    await waitForSocketOpen(socket);
    const authenticationResponse = nextSocketMessage(socket);
    socket.send(wasm.microphone_worker_authenticate_websocket_message(config.accessToken));
    verifyEnvelope(await authenticationResponse, "control", "authenticated");
    const bindResponse = nextSocketMessage(socket);
    socket.send(wasm.microphone_worker_bind_uplink_websocket_message(config.uplinkGrant));
    verifyEnvelope(await bindResponse, "voice_chat", "microphone_uplink_bound");
    return {
      kind: TRANSPORT_WEBSOCKET,
      canSend: () => socket.readyState === WebSocket.OPEN && socket.bufferedAmount < MAX_WEBSOCKET_BUFFERED_BYTES,
      send: async (bytes) => socket.send(bytes),
      close: async () => socket.close(),
    };
  } catch (error) {
    socket.close();
    throw error;
  }
}

function createFrameReader(reader) {
  let pending = new Uint8Array(0);
  async function readExact(length) {
    const output = new Uint8Array(length);
    let offset = 0;
    while (offset < length) {
      if (pending.length === 0) {
        const { value, done } = await reader.read();
        if (done || !value) throw new Error("realtime stream closed mid-frame");
        pending = value;
      }
      const count = Math.min(pending.length, length - offset);
      output.set(pending.subarray(0, count), offset);
      pending = pending.subarray(count);
      offset += count;
    }
    return output;
  }
  return {
    async readFrame() {
      const header = await readExact(4);
      const length = new DataView(header.buffer, header.byteOffset, 4).getUint32(0);
      return readExact(length);
    },
  };
}

function verifyEnvelope(value, expectedModule, expectedKind) {
  const envelope = JSON.parse(typeof value === "string" ? value : new TextDecoder().decode(value));
  if (envelope.module === "control" && envelope.kind === "rejected") {
    throw new Error(`realtime ${expectedModule}/${expectedKind} rejected: ${envelope.payload?.code ?? "unknown"}: ${envelope.payload?.message ?? "no reason provided"}`);
  }
  if (envelope.module !== expectedModule || envelope.kind !== expectedKind) {
    throw new Error(`unexpected realtime response ${String(envelope.module)}/${String(envelope.kind)}; expected ${expectedModule}/${expectedKind}`);
  }
}

function waitForSocketOpen(socket) {
  return new Promise((resolve, reject) => {
    socket.addEventListener("open", resolve, { once: true });
    socket.addEventListener("error", () => reject(new Error("WebSocket connection failed")), { once: true });
  });
}

function nextSocketMessage(socket) {
  return new Promise((resolve, reject) => {
    socket.addEventListener("message", (event) => resolve(event.data), { once: true });
    socket.addEventListener("error", () => reject(new Error("WebSocket control response failed")), { once: true });
  });
}

function validateStartConfig(config) {
  if (!(config.workletPort instanceof MessagePort)) {
    throw new Error("microphone worker start message is missing AudioWorklet port");
  }
  for (const field of [
    "wasmBindgenUrl", "wasmUrl", "realtimeUrl", "realtimeWebsocketUrl",
    "accessToken", "uplinkGrant", "roomId", "senderSessionId",
  ]) {
    if (typeof config[field] !== "string" || config[field].length === 0) {
      throw new Error(`microphone worker start message is missing ${field}`);
    }
  }
  if (![10_000, 20_000].includes(config.frameDurationUs ?? 20_000)) {
    throw new Error("unsupported microphone frame duration");
  }
}

function hexToBytes(value) {
  const normalized = value.replaceAll(":", "").replace(/\s+/g, "");
  if (normalized.length % 2 !== 0) throw new Error("invalid realtime certificate hash");
  const bytes = new Uint8Array(normalized.length / 2);
  for (let index = 0; index < bytes.length; index += 1) {
    bytes[index] = Number.parseInt(normalized.slice(index * 2, index * 2 + 2), 16);
  }
  return bytes;
}

function post(kind, payload = {}) {
  self.postMessage({ kind, ...payload });
}

function failActive(message, detail) {
  post("error", { message, detail });
  void stopActive();
}

function errorMessage(error) {
  return error instanceof Error ? error.message : String(error);
}
