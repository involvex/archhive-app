/** Clamp a seek target into [0, duration] for the R13 frame-picker scrubber. */

export function clampFrameSeek(seconds: number, durationSecs: number): number {
  if (!Number.isFinite(seconds) || seconds < 0) return 0;
  if (!Number.isFinite(durationSecs) || durationSecs <= 0) return 0;
  return Math.min(durationSecs, seconds);
}

/** Prefer live video duration; fall back to scene metadata duration. */
export function resolveFramePickerDuration(
  videoDuration: number | undefined,
  sceneDuration: number | undefined,
): number {
  if (Number.isFinite(videoDuration) && (videoDuration as number) > 0) {
    return videoDuration as number;
  }
  if (Number.isFinite(sceneDuration) && (sceneDuration as number) > 0) {
    return sceneDuration as number;
  }
  return 0;
}
