// Impor Muse Vault AZZAM ke Multi Agent (tahap aman).
// Passphrase hanya dipakai di perangkat ini (WebCrypto), tidak pernah dikirim
// ke server. Server vault hanya memberi ciphertext. Password akun di dalam
// vault SENGAJA tidak disalin ke Multi Agent (accounts.json plaintext);
// pengguna login sekali di WebView akun, sesi tersimpan per akun seperti biasa.

export interface VaultBlob { v?: number; kdf?: string; salt: string; iv: string; ct: string }
export interface VaultAccount {
  label?: string; email?: string; password?: string;
  zone?: string; proxy?: string; notes?: string;
}
export interface VaultImportPlan {
  alias: string; email: string; timezone: string; proxyUrl: string;
}

// Proxy tailnet Altare (tanpa password) yang sudah dipakai ZonaApp/Multi Agent.
export const DEFAULT_VAULT_PROXY = "http://100.81.106.65:18081";
export const DEFAULT_VAULT_URL = "https://hermes-azzam-altare.tail9ac3ed.ts.net:8443";

const ZONE_ALIASES: Record<string, string> = {
  singapore: "Asia/Singapore", singapura: "Asia/Singapore", sg: "Asia/Singapore",
  jakarta: "Asia/Jakarta", indonesia: "Asia/Jakarta", wib: "Asia/Jakarta",
  makassar: "Asia/Makassar", jayapura: "Asia/Jayapura",
  "los angeles": "America/Los_Angeles", "new york": "America/New_York",
  london: "Europe/London", tokyo: "Asia/Tokyo", shanghai: "Asia/Shanghai",
  sydney: "Australia/Sydney", utc: "UTC",
};

export function normalizeVaultZone(raw: string | undefined): string {
  const z = (raw ?? "").trim();
  if (!z) return "Asia/Singapore";
  if (/^[A-Za-z_]+\/[A-Za-z_]+$/.test(z) || z === "UTC") return z;
  return ZONE_ALIASES[z.toLowerCase()] ?? "Asia/Singapore";
}

export function planVaultImport(accounts: VaultAccount[]): VaultImportPlan[] {
  const out: VaultImportPlan[] = [];
  for (const a of accounts ?? []) {
    const email = (a.email ?? "").trim();
    const alias = ((a.label ?? "").trim() || email).slice(0, 60);
    if (!alias) continue;
    const timezone = normalizeVaultZone(a.zone);
    const proxyRaw = (a.proxy ?? "").trim();
    // Kolom proxy vault boleh URL proxy sungguhan atau sekadar referensi teks
    // (mis. "Altare Singapura"). Teks referensi tidak bisa dipakai sebagai
    // proxy, jadi pakai proxy tailnet Altare untuk zona Singapura.
    const proxyUrl = /^(https?|socks5):\/\//i.test(proxyRaw)
      ? proxyRaw
      : timezone === "Asia/Singapore" ? DEFAULT_VAULT_PROXY : "";
    out.push({ alias, email, timezone, proxyUrl });
  }
  return out;
}

function unb64(s: string): Uint8Array {
  const bin = atob(s);
  const bytes = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
  return bytes;
}

export async function decryptVaultBlob(
  blob: VaultBlob, passphrase: string,
): Promise<VaultAccount[]> {
  if (!blob || typeof blob.salt !== "string" || typeof blob.iv !== "string"
      || typeof blob.ct !== "string") {
    throw new Error("Format vault tidak valid.");
  }
  if (!passphrase) throw new Error("Isi passphrase vault dulu.");
  const enc = new TextEncoder();
  const km = await crypto.subtle.importKey(
    "raw", enc.encode(passphrase + "|enc"), "PBKDF2", false, ["deriveKey"]);
  const key = await crypto.subtle.deriveKey(
    { name: "PBKDF2", salt: unb64(blob.salt) as BufferSource, iterations: 600000, hash: "SHA-256" },
    km, { name: "AES-GCM", length: 256 }, false, ["decrypt"]);
  let plain: ArrayBuffer;
  try {
    plain = await crypto.subtle.decrypt(
      { name: "AES-GCM", iv: unb64(blob.iv) as BufferSource }, key, unb64(blob.ct) as BufferSource);
  } catch {
    throw new Error("Passphrase salah atau vault rusak.");
  }
  const data = JSON.parse(new TextDecoder().decode(plain));
  if (data?.check !== "MUSE-VAULT-AZZAM" || !Array.isArray(data.accounts)) {
    throw new Error("Isi vault tidak dikenali.");
  }
  return data.accounts as VaultAccount[];
}
