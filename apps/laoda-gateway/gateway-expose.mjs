// One authenticated Gateway per relay. Visitor TLS terminates only at Gateway.
import { createHash, generateKeyPairSync, randomBytes, timingSafeEqual, X509Certificate } from 'node:crypto';
import { existsSync, lstatSync, mkdirSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { execFileSync } from 'node:child_process';
import { homedir } from 'node:os';
import { join, resolve } from 'node:path';
import { createSecureServer } from 'node:http2';
import { createServer, isIP } from 'node:net';
import { parseArgs } from 'node:util';

const { values } = parseArgs({ options: {
  bind: { type: 'string', default: '0.0.0.0' },
  listen: { type: 'string', default: '7443' },
  https: { type: 'string', default: '443' },
  'state-dir': { type: 'string', default: join(homedir(), '.laoda', 'expose') },
  cert: { type: 'string' }, key: { type: 'string' },
} });
const host = values.bind;
const listen = Number(values.listen), https = Number(values.https);
if (!isIP(host) || listen === https ||
    ![listen, https].every(n => Number.isInteger(n) && n > 0 && n <= 65535)) {
  throw new Error('Invalid --bind IP, --listen, --https');
}
if ((values.cert === undefined) !== (values.key === undefined)) throw new Error('Supply --cert and --key together');
const directory = resolve(values['state-dir']);
function privateFile(name) {
  mkdirSync(directory, { recursive: true, mode: 0o700 });
  const stat = lstatSync(directory);
  if (!stat.isDirectory() || (process.getuid && (stat.uid !== process.getuid() || (stat.mode & 0o077)))) {
    throw new Error('Use an owner-only --state-dir (0700)');
  }
  const path = join(directory, name);
  if (existsSync(path)) {
    const file = lstatSync(path);
    if (!file.isFile() || (process.getuid && (file.uid !== process.getuid() || (file.mode & 0o077)))) {
      throw new Error(`Expected private file (0600): ${path}`);
    }
  }
  return path;
}
function identity() {
  if (values.cert !== undefined) return { key: readFileSync(values.key), cert: readFileSync(values.cert) };
  const key = privateFile('key.pem'), cert = privateFile('cert.pem');
  if (!existsSync(key)) {
    if (existsSync(cert)) throw new Error('Missing Expose private key; restore key.pem before starting');
    const { privateKey: pem } = generateKeyPairSync('ec', {
      namedCurve: 'prime256v1', paramEncoding: 'named',
      privateKeyEncoding: { type: 'pkcs8', format: 'pem' },
    });
    writeFileSync(key, pem, { flag: 'wx', mode: 0o600 });
  }
  // Reissue with the existing key, so renewing the leaf never changes the pin.
  if (!existsSync(cert) || Date.parse(new X509Certificate(readFileSync(cert)).validTo) < Date.now() + 30 * 86400000) {
    const config = join(directory, `req-${process.pid}.cnf`);
    writeFileSync(config, '[req]\ndistinguished_name=dn\nx509_extensions=ext\n[dn]\n[ext]\nbasicConstraints=critical,CA:FALSE\nextendedKeyUsage=serverAuth\n', { flag: 'wx', mode: 0o600 });
    let pem;
    try {
      pem = execFileSync('openssl', ['req', '-new', '-x509', '-sha256', '-days', '3650',
        '-key', key, '-subj', '/CN=Laoda Expose', '-config', config]);
    } finally { rmSync(config, { force: true }); }
    const tmp = `${cert}.${process.pid}.tmp`;
    writeFileSync(tmp, pem, { flag: 'wx', mode: 0o600 });
    try { renameSync(tmp, cert); } finally { rmSync(tmp, { force: true }); }
  }
  return { key: readFileSync(key), cert: readFileSync(cert) };
}
function validatedSecret(value) {
  if (!/^[!-~]{32,256}$/.test(value)) throw new Error('Invalid Expose pairing secret');
  return Buffer.from(value);
}
function pairingSecret(digest) {
  const pairing = privateFile('pairing');
  const current = existsSync(pairing) ? readFileSync(pairing, 'utf8').trimEnd() : null;
  let value = randomBytes(32).toString('hex');
  if (current !== null) {
    const match = /^laoda1:[a-f0-9]{64}:(.+)$/.exec(current);
    if (!match) throw new Error(`Invalid Expose pairing file: ${pairing}`);
    value = match[1];
  }
  const secret = validatedSecret(value);
  const next = `laoda1:${digest}:${value}`;
  if (next !== current) {
    const tmp = `${pairing}.${process.pid}.tmp`;
    writeFileSync(tmp, `${next}\n`, { flag: 'wx', mode: 0o600 });
    try { renameSync(tmp, pairing); } finally { rmSync(tmp, { force: true }); }
  }
  console.log(`Hub pairing file: ${pairing}`);
  return secret;
}
const credentials = identity();
const spki = new X509Certificate(credentials.cert).publicKey.export({ type: 'spki', format: 'der' });
const digest = createHash('sha256').update(spki).digest('hex');
console.log(`Expose SPKI SHA256:${digest}`);
const secret = pairingSecret(digest);
const relay = createSecureServer({
  ...credentials,
  minVersion: 'TLSv1.2', handshakeTimeout: 10000,
  settings: { maxConcurrentStreams: 1025, maxHeaderListSize: 4096 },
});
let owner;
let sequence = 0;
const visitors = new Map();

function send(message) {
  if (!owner || owner.control.destroyed) return;
  if (owner.control.writableLength > 65536) return owner.session.destroy();
  owner.control.write(`${message}\n`);
}
function incoming(socket) {
  if (!owner || visitors.size >= 1024) return socket.destroy();
  const id = String(++sequence);
  const peer = socket.remoteFamily === 'IPv6' ? `[${socket.remoteAddress}]` : socket.remoteAddress;
  const entry = { socket, stream: null };
  visitors.set(id, entry);
  socket.on('error', () => socket.destroy());
  socket.once('close', () => {
    visitors.delete(id);
    if (entry.stream && !entry.stream.writableEnded) entry.stream.destroy();
  });
  socket.setTimeout(10000, () => socket.destroy());
  send(`IN ${id} 0 - ${peer}:${socket.remotePort}`);
}
function authorize(control, headers) {
  const supplied = Buffer.from(headers.authorization ?? '');
  if (owner || supplied.length !== secret.length || !timingSafeEqual(secret, supplied)) {
    control.respond({ ':status': 403 });
    return control.end();
  }
  const session = control.session;
  // Release pending and active visitors if the peer disappears.
  let awaitingPong = false;
  const heartbeat = setInterval(() => {
    if (session.destroyed || session.closed || awaitingPong) return session.destroy();
    awaitingPong = true;
    session.ping(error => {
      if (error) session.destroy();
      awaitingPong = false;
    });
  }, 20000);
  session.once('close', () => clearInterval(heartbeat));
  owner = { session, control };
  control.respond({ ':status': 200 });
  console.log('Gateway connected');
  control.on('data', () => session.destroy()); // Control sends notifications only.
  control.once('end', () => session.destroy());
  control.once('close', () => session.destroy());
}
relay.on('session', session => {
  session.on('error', () => session.destroy());
  const deadline = setTimeout(() => {
    if (owner?.session !== session) session.destroy();
  }, 10000);
  session.once('close', () => {
    clearTimeout(deadline);
    if (owner?.session !== session) return;
    owner = undefined;
    for (const entry of visitors.values()) entry.socket.destroy();
    visitors.clear();
    console.log('Gateway disconnected');
  });
});
relay.on('stream', (stream, headers) => {
  stream.on('error', () => stream.destroy());
  if (headers[':method'] !== 'CONNECT') return stream.close();
  const id = headers['x-visitor'];
  if (id === 'control') return authorize(stream, headers);
  const entry = visitors.get(id);
  if (owner?.session !== stream.session || !entry || entry.stream || entry.socket.destroyed) {
    stream.respond({ ':status': 404 });
    return stream.end();
  }
  const { socket } = entry;
  entry.stream = stream;
  socket.setTimeout(0);
  stream.respond({ ':status': 200 });
  stream.once('close', () => { if (!stream.readableEnded) socket.destroy(); });
  socket.pipe(stream);
  stream.pipe(socket);
});
createServer({ allowHalfOpen: true, pauseOnConnect: true, noDelay: true }, incoming)
  .listen({ host, port: https });
relay.listen({ host, port: listen }, () => console.log(`Expose h2 ${listen}, HTTPS ${https}`));
