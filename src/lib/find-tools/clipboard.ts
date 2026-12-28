import { convertFileSrc } from "@tauri-apps/api/core";
import { isTauri } from "@/lib/tauri";
import { isFindImageName } from "./links";

export async function copyFindText(text: string): Promise<boolean> {
  const value = text.trim();
  if (!value) return false;
  try {
    if (navigator.clipboard?.writeText) {
      await navigator.clipboard.writeText(value);
      return true;
    }
  } catch {
    /* fall through */
  }
  return false;
}

export async function copyFindImageBlob(blob: Blob): Promise<boolean> {
  if (!blob.type.startsWith("image/") && blob.type !== "") return false;
  const type = blob.type.startsWith("image/") ? blob.type : "image/png";
  try {
    if (typeof ClipboardItem === "undefined" || !navigator.clipboard?.write) return false;
    await navigator.clipboard.write([new ClipboardItem({ [type]: blob })]);
    return true;
  } catch {
    return false;
  }
}

/** Read a picked file as a Blob. LAN uses the File; Tauri tries the asset protocol. */
export async function blobFromFindPick(pick: {
  name: string;
  path?: string;
  file?: File;
}): Promise<Blob | null> {
  if (pick.file) return pick.file;
  if (!pick.path || !isTauri() || !isFindImageName(pick.name)) return null;
  try {
    const response = await fetch(convertFileSrc(pick.path));
    if (!response.ok) return null;
    return await response.blob();
  } catch {
    return null;
  }
}
