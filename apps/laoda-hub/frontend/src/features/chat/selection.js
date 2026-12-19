const key = 'hub-chat-selection';
const newChat = 'new';

function parseId(value) {
  const id = Number(value);
  return /^[1-9]\d*$/.test(value ?? '') && Number.isSafeInteger(id) ? id : null;
}

function read(storage) {
  try { return window[storage].getItem(key); } catch { return null; }
}

function write(storage, value) {
  try {
    if (value === null) window[storage].removeItem(key);
    else window[storage].setItem(key, value);
  } catch { /* URL recovery still works when storage is unavailable. */ }
}

export function chatIdFromHash() {
  return parseId(location.hash.slice(1));
}

export function rememberTabChat(id) {
  write('sessionStorage', id === null ? newChat : String(id));
}

export function rememberRecentChat(id) {
  write('localStorage', String(id));
}

export function restoreChat() {
  const linked = chatIdFromHash();
  const session = read('sessionStorage');
  const id = linked ?? (session === newChat ? null : parseId(session) ?? parseId(read('localStorage')));
  rememberTabChat(id);
  return { id, fromLink: linked !== null && linked !== parseId(session) };
}

export function forgetRecentChat(id) {
  if (parseId(read('localStorage')) === id) write('localStorage', null);
}

export function writeChatHash(id) {
  const hash = id === null ? '' : `#${id}`;
  if (location.hash !== hash) history.replaceState(history.state, '', location.pathname + location.search + hash);
}
