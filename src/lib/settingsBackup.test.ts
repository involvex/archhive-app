import { describe, expect, it } from "vitest";
import type { SettingsBackup } from "@/lib/types";
import {
  backupNeedsPassword,
  cookieExportPasswordError,
  encryptedCookieSiteCount,
  isSupportedSettingsBackupSchema,
} from "@/lib/settingsBackup";

const baseBackup = {
  schema_version: 2,
  app_version: "0.9.10",
  exported_at: "2026-12-26T00:00:00Z",
  settings: {} as SettingsBackup["settings"],
  cookies: [],
} satisfies SettingsBackup;

describe("settingsBackup helpers", () => {
  it("accepts schema 1 and 2 only", () => {
    expect(isSupportedSettingsBackupSchema(1)).toBe(true);
    expect(isSupportedSettingsBackupSchema(2)).toBe(true);
    expect(isSupportedSettingsBackupSchema(3)).toBe(false);
  });

  it("requires a password only when an encrypted cookie bundle is present", () => {
    expect(backupNeedsPassword(baseBackup)).toBe(false);
    expect(
      backupNeedsPassword({
        ...baseBackup,
        encrypted_cookies: {
          kdf: "pbkdf2-hmac-sha256",
          iterations: 120000,
          salt: "c2FsdA==",
          nonce: "bm9uY2U=",
          ciphertext: "Y2lwaGVy",
        },
      }),
    ).toBe(true);
  });

  it("refuses empty, short, or mismatched cookie-export passwords", () => {
    expect(cookieExportPasswordError("", "")).toMatch(/requires a password/);
    expect(cookieExportPasswordError("short", "short")).toMatch(/at least 8/);
    expect(cookieExportPasswordError("long-enough", "different")).toMatch(/does not match/);
    expect(cookieExportPasswordError("long-enough", "long-enough")).toBeNull();
  });

  it("reports plaintext cookie counts only for unencrypted backups", () => {
    expect(encryptedCookieSiteCount({ ...baseBackup, cookies: [] })).toBe(0);
    expect(
      encryptedCookieSiteCount({
        ...baseBackup,
        schema_version: 1,
        cookies: [{ site_id: "reddit", netscape: "x" }],
      }),
    ).toBe(1);
    expect(
      encryptedCookieSiteCount({
        ...baseBackup,
        encrypted_cookies: {
          kdf: "pbkdf2-hmac-sha256",
          iterations: 120000,
          salt: "c2FsdA==",
          nonce: "bm9uY2U=",
          ciphertext: "Y2lwaGVy",
        },
      }),
    ).toBeNull();
  });
});
