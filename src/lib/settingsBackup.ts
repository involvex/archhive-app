import type { SettingsBackup } from "@/lib/types";

export const COOKIE_EXPORT_MIN_PASSWORD_LEN = 8;

export function isSupportedSettingsBackupSchema(version: number): boolean {
  return version === 1 || version === 2;
}

/** Schema 2 encrypted bundles need a password; legacy schema 1 plaintext does not. */
export function backupNeedsPassword(backup: SettingsBackup): boolean {
  return Boolean(backup.encrypted_cookies);
}

export function cookieExportPasswordError(password: string, confirm: string): string | null {
  if (!password) {
    return "Cookie export requires a password.";
  }
  if (password.length < COOKIE_EXPORT_MIN_PASSWORD_LEN) {
    return `Password must be at least ${COOKIE_EXPORT_MIN_PASSWORD_LEN} characters.`;
  }
  if (password !== confirm) {
    return "Password confirmation does not match.";
  }
  return null;
}

export function encryptedCookieSiteCount(backup: SettingsBackup): number | null {
  if (backup.encrypted_cookies) {
    return null;
  }
  return backup.cookies?.length ?? 0;
}
