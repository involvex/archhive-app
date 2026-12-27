/** Create a blob: URL for a WebVTT payload so `<track>` can load it. */
export function vttBlobUrl(vtt: string): string {
  return URL.createObjectURL(new Blob([vtt], { type: "text/vtt" }));
}
