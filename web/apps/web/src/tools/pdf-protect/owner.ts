/** The characters of a generated owner password: letters and digits, so every viewer and every field takes it. */
export const OWNER_ALPHABET = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789';

/** Its length: 32 characters of 62 are about 190 bits. */
export const OWNER_LENGTH = 32;

/**
 * A password nobody knows, for the owner of a file that only has an open password (qpdf refuses an
 * empty owner password next to an open one: anyone could take the owner rights). It is made from
 * `crypto.getRandomValues`; bytes of 248 and above are dropped, so the 62 characters are equally likely
 * (256 is not a multiple of 62), and it is never shown, stored or sent.
 */
export function randomOwner(
  random: (bytes: Uint8Array<ArrayBuffer>) => void = (bytes) => {
    crypto.getRandomValues(bytes);
  },
): string {
  const limit = 256 - (256 % OWNER_ALPHABET.length);
  let password = '';
  while (password.length < OWNER_LENGTH) {
    const bytes = new Uint8Array(OWNER_LENGTH * 2);
    random(bytes);
    for (const byte of bytes) {
      if (byte < limit && password.length < OWNER_LENGTH) {
        password += OWNER_ALPHABET.charAt(byte % OWNER_ALPHABET.length);
      }
    }
  }
  return password;
}
