import test from 'node:test';
import assert from 'node:assert/strict';
import { configuration } from '../../frontend/src/features/proxy/configuration.js';

const base = 'http://127.0.0.1:8789/v1';
const models = [
  { id: 'a', input: ['text', 'image'], reasoning: true, contextWindow: 1234, maxTokens: 512, thinkingLevelMap: { high: 'high', max: 'max' } },
  { id: 'b', input: ['text'], reasoning: false },
];
test('Codex CLI and Desktop export the same authenticated Responses provider', () => {
  const cli = configuration('codex', base + '/', models, 'test-key');
  assert.equal(cli, configuration('desktop', base, models, 'test-key'));
  for (const text of ['model = "a"', `base_url = "${base}"`, 'experimental_bearer_token = "test-key"', `model_catalog_url = "${base}/codex-models"`, 'supports_websockets = false', 'capabilities.remote_compaction = "v2"']) assert.ok(cli.includes(text));
});
test('Pi preserves selected model capabilities and OpenCode exports all selected models', () => {
  const pi = JSON.parse(configuration('pi', base, models, 'test-key')).providers['openai-plan'];
  assert.deepEqual(pi.models, models);
  assert.equal(pi.api, 'openai-responses'); assert.equal(pi.apiKey, 'test-key');
  const opencode = JSON.parse(configuration('opencode', base, models, 'test-key')).providers.codex_proxy;
  assert.deepEqual(Object.keys(opencode.models), ['a', 'b']);
  assert.equal(opencode.settings.baseURL, base);
});
test('cURL exports a streaming request with safe shell quoting', () => {
  const script = configuration('curl', base, models, "test'key");
  assert.ok(script.includes('curl -N'));
  assert.ok(script.includes('test\'\\\'\'key'));
  assert.ok(script.includes('"stream": true'));
});
test('rejects malformed addresses, model identifiers and empty selections', () => {
  for (const address of ['javascript:alert(1)', 'http://name:password@localhost/v1', base + '?token=x', base + '#x', 'https://example.com/\n']) assert.throws(() => configuration('codex', address, models, 'key'));
  assert.throws(() => configuration('pi', base, [], 'key'));
  assert.throws(() => configuration('curl', base, [{ id: 'bad\nmodel' }], 'key'));
});
