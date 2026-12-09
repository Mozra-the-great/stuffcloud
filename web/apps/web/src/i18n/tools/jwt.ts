import { defineMessages, type ScopeKey } from '../scope.ts';
import type { Message } from '../types.ts';

/** English texts of the jwt tool: the source of the keys. */
export const en = {
  'jwt.token': 'Token',
  'jwt.tokenHint':
    'Paste a JSON Web Token. It stays in this page: it is not sent anywhere, not saved and not written to a log.',
  'jwt.error.tooLong': 'This token is too long (at most {max} characters).',
  'jwt.error.encrypted':
    'This is an encrypted token (JWE, five parts). Its contents cannot be read without the key.',
  'jwt.error.parts': 'A token has three parts joined by dots: header.payload.signature.',
  'jwt.error.base64': 'The header or the payload is not valid Base64url.',
  'jwt.error.utf8': 'The header or the payload is not valid UTF-8 text.',
  'jwt.error.headerJson': 'The header is not valid JSON.',
  'jwt.error.headerObject': 'The header must be a JSON object.',
  'jwt.warning':
    'Decoded only, not verified. Anyone can read a token, and anyone can write one that looks right. Trust what it says only after its signature was checked with the right key.',
  'jwt.unsecured': 'This token names the algorithm "none": nobody signed it, so it proves nothing.',
  'jwt.header': 'Header',
  'jwt.payload': 'Payload',
  'jwt.copy.header': 'Copy header',
  'jwt.copy.payload': 'Copy payload',
  'jwt.payload.notObject': 'The payload is not a JSON object, so it is shown as it is.',
  'jwt.times': 'Times',
  'jwt.times.caption': 'The time claims of the token',
  'jwt.col.claim': 'Claim',
  'jwt.col.time': 'Time',
  'jwt.col.state': 'State',
  'jwt.claim.exp': 'Expires (exp)',
  'jwt.claim.nbf': 'Not before (nbf)',
  'jwt.claim.iat': 'Issued at (iat)',
  'jwt.state.expired': 'Expired {relative}',
  'jwt.state.notExpired': 'Expires {relative}',
  'jwt.state.notYetValid': 'Not valid yet: valid {relative}',
  'jwt.state.validSince': 'Valid since {relative}',
  'jwt.state.issued': 'Issued {relative}',
  'jwt.times.problem': '"{claim}" is not a time: it should be a number of seconds since 1970.',
  'jwt.signature': 'Signature',
  'jwt.signature.none': 'This token has no signature.',
  'jwt.algorithm': 'Algorithm in the header: {algorithm}',
  'jwt.algorithm.unknown': 'The header names no algorithm (alg).',
  'jwt.verify': 'Check the signature',
  'jwt.verify.intro':
    'Paste the key and the signature is checked here, in your browser. Supported: {algorithms}. The key stays in this page too.',
  'jwt.key': 'Key',
  'jwt.key.hint':
    'The secret of an HS token, or the public key of an RS, PS or ES token as PEM (BEGIN PUBLIC KEY) or JWK.',
  'jwt.key.hintSecret': 'The shared secret as text, or a JWK of type oct.',
  'jwt.key.hintPublic':
    'The public key as PEM (BEGIN PUBLIC KEY) or JWK. Never paste a private key.',
  'jwt.key.base64': 'The secret is Base64 or Base64url encoded',
  'jwt.verify.button': 'Verify signature',
  'jwt.verify.valid': 'The signature is valid for this key.',
  'jwt.verify.validNote':
    'This only shows that the token was signed with this key. It does not check exp, nbf, iss or aud: do that where you use the token.',
  'jwt.verify.invalid': 'The signature does NOT match this key.',
  'jwt.verify.noAlgorithm':
    'The header has no algorithm (alg), so the signature cannot be checked.',
  'jwt.verify.unsecured': 'The algorithm is "none": there is no signature to check.',
  'jwt.verify.unsupportedAlgorithm': 'The algorithm {algorithm} is not supported here.',
  'jwt.verify.unsupportedHeader':
    'The header uses "crit" or "b64": false, which this check does not handle.',
  'jwt.verify.noSignature': 'The token has no signature.',
  'jwt.verify.badSignature': 'The signature is not valid Base64url.',
  'jwt.verify.noKey': 'Paste a key first.',
  'jwt.verify.keyTooLong': 'This key is too long (at most {max} characters).',
  'jwt.verify.keyKind':
    'This key is of the wrong kind for {algorithm}. HS tokens need a shared secret; RS, PS and ES tokens need a public key. A public key is never accepted as an HMAC secret.',
  'jwt.verify.keyPrivate':
    'This is a private key. Paste the public key instead, and keep private keys out of web pages.',
  'jwt.verify.keyPem':
    'Only a public key (BEGIN PUBLIC KEY) is accepted, not this kind of PEM block. Take the public key out of a certificate first.',
  'jwt.verify.keyInvalid':
    'The key cannot be used for {algorithm}: it may be malformed, of the wrong type, or on another curve than the algorithm names.',
} as const satisfies Readonly<Record<string, Message>>;

/** German texts: exactly the keys of `en` (a missing or an extra key does not compile). */
export const de: Readonly<Record<keyof typeof en, Message>> = {
  'jwt.token': 'Token',
  'jwt.tokenHint':
    'Füge ein JSON Web Token ein. Es bleibt auf dieser Seite: Es wird nirgendwohin gesendet, nicht gespeichert und nicht in ein Log geschrieben.',
  'jwt.error.tooLong': 'Dieses Token ist zu lang (höchstens {max} Zeichen).',
  'jwt.error.encrypted':
    'Das ist ein verschlüsseltes Token (JWE, fünf Teile). Ohne den Schlüssel lässt sich der Inhalt nicht lesen.',
  'jwt.error.parts': 'Ein Token hat drei durch Punkte verbundene Teile: Header.Payload.Signatur.',
  'jwt.error.base64': 'Header oder Payload ist kein gültiges Base64url.',
  'jwt.error.utf8': 'Header oder Payload ist kein gültiger UTF-8-Text.',
  'jwt.error.headerJson': 'Der Header ist kein gültiges JSON.',
  'jwt.error.headerObject': 'Der Header muss ein JSON-Objekt sein.',
  'jwt.warning':
    'Nur dekodiert, nicht geprüft. Jeder kann ein Token lesen, und jeder kann eines schreiben, das echt aussieht. Vertraue seinem Inhalt erst, nachdem die Signatur mit dem richtigen Schlüssel geprüft wurde.',
  'jwt.unsecured':
    'Dieses Token nennt den Algorithmus "none": Niemand hat es signiert, es beweist also nichts.',
  'jwt.header': 'Header',
  'jwt.payload': 'Payload',
  'jwt.copy.header': 'Header kopieren',
  'jwt.copy.payload': 'Payload kopieren',
  'jwt.payload.notObject': 'Die Payload ist kein JSON-Objekt und wird deshalb unverändert gezeigt.',
  'jwt.times': 'Zeiten',
  'jwt.times.caption': 'Die Zeit-Claims des Tokens',
  'jwt.col.claim': 'Claim',
  'jwt.col.time': 'Zeit',
  'jwt.col.state': 'Zustand',
  'jwt.claim.exp': 'Läuft ab (exp)',
  'jwt.claim.nbf': 'Nicht vor (nbf)',
  'jwt.claim.iat': 'Ausgestellt (iat)',
  'jwt.state.expired': 'Abgelaufen {relative}',
  'jwt.state.notExpired': 'Läuft ab {relative}',
  'jwt.state.notYetValid': 'Noch nicht gültig: gültig {relative}',
  'jwt.state.validSince': 'Gültig seit {relative}',
  'jwt.state.issued': 'Ausgestellt {relative}',
  'jwt.times.problem': '"{claim}" ist keine Zeit: Es sollte eine Zahl in Sekunden seit 1970 sein.',
  'jwt.signature': 'Signatur',
  'jwt.signature.none': 'Dieses Token hat keine Signatur.',
  'jwt.algorithm': 'Algorithmus im Header: {algorithm}',
  'jwt.algorithm.unknown': 'Der Header nennt keinen Algorithmus (alg).',
  'jwt.verify': 'Signatur prüfen',
  'jwt.verify.intro':
    'Füge den Schlüssel ein, und die Signatur wird hier in deinem Browser geprüft. Unterstützt: {algorithms}. Auch der Schlüssel bleibt auf dieser Seite.',
  'jwt.key': 'Schlüssel',
  'jwt.key.hint':
    'Das Geheimnis eines HS-Tokens oder der öffentliche Schlüssel eines RS-, PS- oder ES-Tokens als PEM (BEGIN PUBLIC KEY) oder JWK.',
  'jwt.key.hintSecret': 'Das gemeinsame Geheimnis als Text oder ein JWK vom Typ oct.',
  'jwt.key.hintPublic':
    'Der öffentliche Schlüssel als PEM (BEGIN PUBLIC KEY) oder JWK. Füge nie einen privaten Schlüssel ein.',
  'jwt.key.base64': 'Das Geheimnis ist Base64- oder Base64url-kodiert',
  'jwt.verify.button': 'Signatur prüfen',
  'jwt.verify.valid': 'Die Signatur ist für diesen Schlüssel gültig.',
  'jwt.verify.validNote':
    'Das zeigt nur, dass das Token mit diesem Schlüssel signiert wurde. exp, nbf, iss und aud werden nicht geprüft: Das gehört dorthin, wo du das Token verwendest.',
  'jwt.verify.invalid': 'Die Signatur passt NICHT zu diesem Schlüssel.',
  'jwt.verify.noAlgorithm':
    'Der Header enthält keinen Algorithmus (alg), die Signatur lässt sich also nicht prüfen.',
  'jwt.verify.unsecured': 'Der Algorithmus ist "none": Es gibt keine Signatur zu prüfen.',
  'jwt.verify.unsupportedAlgorithm': 'Der Algorithmus {algorithm} wird hier nicht unterstützt.',
  'jwt.verify.unsupportedHeader':
    'Der Header verwendet "crit" oder "b64": false, was diese Prüfung nicht behandelt.',
  'jwt.verify.noSignature': 'Das Token hat keine Signatur.',
  'jwt.verify.badSignature': 'Die Signatur ist kein gültiges Base64url.',
  'jwt.verify.noKey': 'Füge zuerst einen Schlüssel ein.',
  'jwt.verify.keyTooLong': 'Dieser Schlüssel ist zu lang (höchstens {max} Zeichen).',
  'jwt.verify.keyKind':
    'Dieser Schlüssel hat die falsche Art für {algorithm}. HS-Tokens brauchen ein gemeinsames Geheimnis; RS-, PS- und ES-Tokens einen öffentlichen Schlüssel. Ein öffentlicher Schlüssel wird nie als HMAC-Geheimnis angenommen.',
  'jwt.verify.keyPrivate':
    'Das ist ein privater Schlüssel. Füge stattdessen den öffentlichen ein, und halte private Schlüssel aus Webseiten heraus.',
  'jwt.verify.keyPem':
    'Angenommen wird nur ein öffentlicher Schlüssel (BEGIN PUBLIC KEY), nicht diese Art PEM-Block. Nimm den öffentlichen Schlüssel zuerst aus dem Zertifikat.',
  'jwt.verify.keyInvalid':
    'Der Schlüssel lässt sich für {algorithm} nicht verwenden: Er kann fehlerhaft sein, den falschen Typ haben oder auf einer anderen Kurve liegen, als der Algorithmus nennt.',
};

export const messages = defineMessages(en, de);

/** Text for a key of this scope, its bases or the shell, in the current language. */
export const t = messages.t;

export type MessageKey = ScopeKey<typeof messages>;
