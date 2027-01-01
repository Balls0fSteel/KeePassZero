// Manual integration fixture. Run with Node, then visit the loopback page in
// a disposable profile. Use only a synthetic database. No storage or logs.
import http from 'node:http';
import crypto from 'node:crypto';

const origin = 'http://localhost:17342';
const sha = bytes => crypto.createHash('sha256').update(bytes).digest();
const bin = value => Buffer.from(value, 'base64url');
let id, key, challenge;
const page = `<!doctype html>
<title>Local VaultBadger trial</title>
<h1>Local VaultBadger trial</h1>
<p>Disposable profiles and synthetic data only. This form does not submit.</p>
<form onsubmit="return false">
<label>Username <input autocomplete="username" name="username"></label>
<label>Password <input type="password" autocomplete="current-password"></label>
<label>Code <input autocomplete="one-time-code"></label>
</form>
<p><button onclick="run(true)">Create a passkey</button>
<button onclick="run(false)">Sign in</button></p><p id="result">Ready</p>
<script>
const bytes = s => Uint8Array.from(atob(s.replaceAll('-','+').replaceAll('_','/')), c => c.charCodeAt(0));
async function run(make) {
  result.textContent = 'Waiting for approval';
  try {
    const c = await (await fetch('/challenge')).json();
    const options = {challenge:bytes(c.challenge), timeout:90000};
    const cred = make ? await navigator.credentials.create({publicKey:{
      ...options, rp:{id:'localhost', name:'Local trial'},
      user:{id:crypto.getRandomValues(new Uint8Array(16)), name:'trial', displayName:'Trial'},
      pubKeyCredParams:[{type:'public-key',alg:-7}],
      authenticatorSelection:{residentKey:'required',userVerification:'required'}, attestation:'none'
    }}) : await navigator.credentials.get({publicKey:{
      ...options, rpId:'localhost', userVerification:'required',
      allowCredentials:[{type:'public-key',id:bytes(c.id)}]
    }});
    if (!(cred instanceof PublicKeyCredential)) throw new Error();
    const client = cred.response.clientDataJSON;
    if (!(client instanceof ArrayBuffer)) throw new Error();
    const reply = await fetch('/verify',{method:'POST', body:JSON.stringify({make,cred})});
    result.textContent = await reply.text();
  } catch(e) { result.textContent = e.name; }
}
</script>`;

http.createServer(async (req, res) => {
  res.setHeader('Cache-Control', 'no-store');
  if (req.headers.host !== new URL(origin).host ||
      (req.headers.origin && req.headers.origin !== origin)) {
    res.writeHead(403).end();
    return;
  }
  if (req.url === '/challenge') {
    challenge = crypto.randomBytes(32).toString('base64url');
    res.end(JSON.stringify({challenge, id}));
    return;
  }
  if (req.url !== '/verify') {
    res.setHeader('Content-Type', 'text/html');
    res.end(page);
    return;
  }
  try {
    let body = '';
    for await (const chunk of req) {
      body += chunk;
      if (body.length > 65536) throw new Error();
    }
    const { make, cred } = JSON.parse(body);
    const r = cred.response;
    const auth = bin(r.authenticatorData);
    const client = JSON.parse(bin(r.clientDataJSON));
    if (client.type !== (make ? 'webauthn.create' : 'webauthn.get') ||
        !challenge || client.challenge !== challenge || client.origin !== origin ||
        !auth.subarray(0,32).equals(sha('localhost')) || (auth[32] & 5) !== 5) throw new Error();
    challenge = null;
    if (make) {
      if (!(auth[32] & 64) || !auth.subarray(55,55 + auth.readUInt16BE(53)).equals(bin(cred.rawId))) {
        throw new Error();
      }
      key = crypto.createPublicKey({key:bin(r.publicKey),format:'der',type:'spki'});
      id = cred.rawId;
      res.end('Registered with user verification');
    } else {
      const signed = Buffer.concat([auth, sha(bin(r.clientDataJSON))]);
      if (id !== cred.rawId || !crypto.verify('sha256', signed, key, bin(r.signature))) throw new Error();
      res.end('Signed in with verified signature');
    }
  } catch {
    res.end('Verification failed');
  }
}).listen(17342, '127.0.0.1');
