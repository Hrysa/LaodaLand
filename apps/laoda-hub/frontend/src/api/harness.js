export async function harness(action, id, extra = {}) {
  const response = await fetch('/api/harness', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json', 'x-laoda-console': '1' },
    body: JSON.stringify({ action, id, ...extra }),
    signal: AbortSignal.timeout(10000),
  });
  const text = await response.text();
  if (!response.ok) {
    let message = text;
    try { message = JSON.parse(text).error || text; } catch { /* Server may return plain text. */ }
    throw Error(message || `HTTP ${response.status}`);
  }
  return JSON.parse(text);
}
