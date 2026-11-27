import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import vm from 'node:vm';

const source = readFileSync(new URL('../microphone-uplink-worker.js', import.meta.url), 'utf8')
  .replace(/^import \{ recordPcmInputProfile, emitSendProfile \}[^\n]*\n/, '');

function frame(module, kind, payload = {}) {
  const body = new TextEncoder().encode(JSON.stringify({ module, kind, payload }));
  const result = new Uint8Array(body.length + 4);
  new DataView(result.buffer).setUint32(0, body.length);
  result.set(body, 4);
  return result;
}

function createWorker(rejectBinding = false) {
  const streams = [];
  const datagrams = [];
  const notifications = [];
  let authenticated = false;
  let closed = false;
  class FakeWebTransport {
    ready = Promise.resolve();
    closed = Promise.resolve();
    datagrams = { writable: { getWriter: () => ({
      desiredSize: 1,
      write: async bytes => datagrams.push(bytes),
      close: async () => {},
    }) } };
    async createBidirectionalStream() {
      const index = streams.length;
      const requests = [];
      const responses = [];
      streams.push(requests);
      return {
        readable: { getReader: () => ({
          read: async () => ({ value: responses.shift(), done: false }),
        }) },
        writable: { getWriter: () => ({
          write: async bytes => {
            const request = JSON.parse(new TextDecoder().decode(bytes.subarray(4)));
            requests.push(request.kind);
            if (index === 0 && request.module === 'control' && request.kind === 'authenticate') {
              authenticated = true;
              responses.push(frame('control', 'authenticated'));
            } else if (index > 0 && authenticated && request.module === 'voice_chat' && request.kind === 'bind_microphone_uplink' && !rejectBinding) {
              responses.push(frame('voice_chat', 'microphone_uplink_bound'));
            } else {
              responses.push(frame('control', 'rejected', {
                code: 'bad_request', message: 'Reliable stream already belongs to another realtime module.',
              }));
            }
          },
          close: async () => {},
        }) },
      };
    }
    close() { closed = true; }
  }
  const context = vm.createContext({
    WebTransport: FakeWebTransport,
    Uint8Array,
    TextDecoder,
    self: { postMessage: message => notifications.push(message) },
    config: { realtimeUrl: 'https://localhost/realtime', accessToken: 'test-token', uplinkGrant: 'test-grant' },
    wasm: {
      microphone_worker_authenticate_webtransport_frame: () => frame('control', 'authenticate'),
      microphone_worker_bind_uplink_webtransport_frame: () => frame('voice_chat', 'bind_microphone_uplink'),
    },
  });
  vm.runInContext(source, context);
  return { context, streams, datagrams, notifications, isClosed: () => closed };
}

test('worker_authenticates_and_binds_uplink_on_separate_webtransport_streams', async () => {
  const { context, streams, datagrams, notifications, isClosed } = createWorker();
  const transport = await vm.runInContext('connectRealtime(config, wasm)', context);
  assert.equal(transport.kind, 'webtransport');
  assert.deepEqual(streams, [['authenticate'], ['bind_microphone_uplink']]);
  assert.deepEqual(notifications, []);
  const audio = new Uint8Array([1, 2, 3]);
  await transport.send(audio);
  assert.deepEqual(datagrams, [audio]);
  await transport.close();
  assert.equal(isClosed(), true);
});

test('worker_reports_rejection_reason_and_closes_failed_webtransport_session', async () => {
  const { context, isClosed } = createWorker(true);
  await assert.rejects(vm.runInContext('connectWebTransport(config, wasm)', context), error => {
    assert.match(error.message, /voice_chat/);
    assert.match(error.message, /bad_request/);
    assert.match(error.message, /Reliable stream already belongs to another realtime module/);
    return true;
  });
  assert.equal(isClosed(), true);
});
