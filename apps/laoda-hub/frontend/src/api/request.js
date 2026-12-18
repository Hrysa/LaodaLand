export async function request(path, body) {
  const response = await fetch(path, {
    ...(body === undefined ? {} : { method:'POST', headers:{ 'Content-Type':'application/json', 'x-laoda-console':'1' }, body:JSON.stringify(body) }),
    signal:AbortSignal.timeout(45000),
  });
  const value = await response.json().catch(() => ({}));
  if (!response.ok) throw Error(typeof value.error === 'string' ? value.error : value.message || `请求失败 (${response.status})`);
  return value;
}
