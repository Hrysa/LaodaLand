export function configuration(client, address, models, key) {
  const url = new URL(address);
  if (!['http:', 'https:'].includes(url.protocol) || url.username || url.password || url.search || url.hash
      || !/^https?:\/\//i.test(address) || /[?#\s]/.test(address)) throw new Error('Invalid base URL');
  const base = url.href.replace(/\/+$/, '');
  if (!models.length || models.some(m => !/^[a-zA-Z0-9][a-zA-Z0-9._:/-]*$/.test(m.id)))
    throw new Error('Invalid model ID');
  const model = models[0].id;
  const json = value => JSON.stringify(value, null, 2);
  switch (client) {
    case 'codex':
    case 'desktop':
      return [
        'model = ' + json(model), 'model_provider = "codex_proxy"', '',
        '[model_providers.codex_proxy]', 'name = "Host Codex proxy"',
        'base_url = ' + json(base), 'experimental_bearer_token = ' + json(key),
        'model_catalog_url = ' + json(base + '/codex-models'),
        'wire_api = "responses"', 'requires_openai_auth = false', 'supports_websockets = false',
        'capabilities.remote_compaction = "v2"',
      ].join('\n');
    case 'pi':
      return json({ providers: { 'openai-plan': {
        baseUrl: base, api: 'openai-responses', apiKey: key,
        compat: { supportsMaxOutputTokens: false }, models,
      } } });
    case 'opencode':
      return json({ $schema: 'https://opencode.ai/config.json', providers: { codex_proxy: {
        name: 'Codex Proxy', package: '@opencode/ai/providers/openai/responses',
        settings: { baseURL: base, apiKey: key }, body: { store: false },
        models: Object.fromEntries(models.map(m => [m.id, { name: m.id }])),
      } } });
    case 'curl': {
      const quote = value => "'" + value.replaceAll("'", "'\\''") + "'";
      return [
        'curl -N ' + quote(base + '/responses'),
        '  -H ' + quote('Authorization: Bearer ' + key),
        "  -H 'Content-Type: application/json'",
        '  -d ' + quote(json({ model, stream: true, store: false, instructions: 'Answer briefly.',
          input: [{ role: 'user', content: 'Hello' }] })),
      ].join(' ' + String.fromCharCode(92) + '\n');
    }
    default: throw new Error('Unknown client');
  }
}
