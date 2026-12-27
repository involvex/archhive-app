import { createRef } from "react";
import { render, waitFor } from "@testing-library/react";
import { describe, it, expect, beforeAll, afterAll, vi } from "vitest";
import { HlsVideoPlayer } from "./HlsVideoPlayer";

// vitest.setup stubs document.createElement for download helpers; restore real DOM
// creation so <video> mounts correctly in this suite.
const createElementStub = document.createElement;

beforeAll(() => {
  document.createElement = Document.prototype.createElement.bind(document);
});

afterAll(() => {
  document.createElement = createElementStub as typeof document.createElement;
});

describe("HlsVideoPlayer", () => {
  it("sets progressive src on the video element (merged ref)", async () => {
    const progressiveSrc = "https://example.com/library/clip.mp4";
    const videoRef = createRef<HTMLVideoElement>();

    render(
      <HlsVideoPlayer
        ref={videoRef}
        src={progressiveSrc}
        controls
        playsInline
        preload="metadata"
      />,
    );

    await waitFor(() => {
      expect(videoRef.current).toBeInstanceOf(HTMLVideoElement);
    });

    const video = videoRef.current!;
    expect(video.getAttribute("src")).toBe(progressiveSrc);
    // Property may be absolutized by the browser; still must include the path.
    expect(video.src).toContain("clip.mp4");
  });

  it("forwards the ref to the same element used for playback", async () => {
    const videoRef = createRef<HTMLVideoElement>();
    const { container } = render(<HlsVideoPlayer ref={videoRef} src="https://example.com/a.mp4" />);

    await waitFor(() => {
      expect(videoRef.current).toBeTruthy();
    });

    const fromDom = container.querySelector("video");
    expect(fromDom).toBe(videoRef.current);
  });

  it("mounts a WebVTT track when subtitleSrc is set", async () => {
    const { container } = render(
      <HlsVideoPlayer
        src="https://example.com/a.mp4"
        subtitleSrc="blob:https://example.com/subs"
        subtitleLang="en"
        subtitleLabel="English"
      />,
    );
    await waitFor(() => {
      const track = container.querySelector("track");
      expect(track).toBeTruthy();
      expect(track?.getAttribute("src")).toBe("blob:https://example.com/subs");
      expect(track?.getAttribute("srclang")).toBe("en");
    });
  });

  it("applies playbackRate to the video element", async () => {
    const videoRef = createRef<HTMLVideoElement>();
    render(
      <HlsVideoPlayer
        ref={videoRef}
        src="https://example.com/library/clip.mp4"
        playbackRate={1.5}
      />,
    );

    await waitFor(() => {
      expect(videoRef.current).toBeInstanceOf(HTMLVideoElement);
      expect(videoRef.current!.playbackRate).toBe(1.5);
    });
  });

  it("resumes playback when the document becomes visible again", async () => {
    const play = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(HTMLMediaElement.prototype, "play", {
      configurable: true,
      value: play,
    });
    const videoRef = createRef<HTMLVideoElement>();
    render(
      <HlsVideoPlayer
        ref={videoRef}
        src="https://example.com/library/clip.mp4"
        autoPlay
        playsInline
      />,
    );
    await waitFor(() => {
      expect(videoRef.current).toBeInstanceOf(HTMLVideoElement);
    });
    play.mockClear();
    Object.defineProperty(document, "visibilityState", {
      configurable: true,
      get: () => "visible",
    });
    document.dispatchEvent(new Event("visibilitychange"));
    expect(play).toHaveBeenCalled();
  });

  it("resumes VOD at the current time instead of seeking to the end", async () => {
    const play = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(HTMLMediaElement.prototype, "play", {
      configurable: true,
      value: play,
    });
    const videoRef = createRef<HTMLVideoElement>();
    render(
      <HlsVideoPlayer
        ref={videoRef}
        src="https://example.com/library/clip.mp4"
        autoPlay
        playsInline
      />,
    );
    await waitFor(() => {
      expect(videoRef.current).toBeInstanceOf(HTMLVideoElement);
    });
    const video = videoRef.current!;
    Object.defineProperty(video, "currentTime", {
      configurable: true,
      writable: true,
      value: 12,
    });
    Object.defineProperty(video, "seekable", {
      configurable: true,
      value: {
        length: 1,
        start: () => 0,
        end: () => 120,
      },
    });
    play.mockClear();
    Object.defineProperty(document, "visibilityState", {
      configurable: true,
      get: () => "visible",
    });
    document.dispatchEvent(new Event("visibilitychange"));
    expect(video.currentTime).toBe(12);
    expect(play).toHaveBeenCalled();
  });

  it("seeks live playback to the live edge when returning to the foreground", async () => {
    const play = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(HTMLMediaElement.prototype, "play", {
      configurable: true,
      value: play,
    });
    const videoRef = createRef<HTMLVideoElement>();
    render(
      <HlsVideoPlayer
        ref={videoRef}
        src="https://example.com/live.m3u8"
        autoPlay
        playsInline
        isLive
      />,
    );
    await waitFor(() => {
      expect(videoRef.current).toBeInstanceOf(HTMLVideoElement);
    });
    const video = videoRef.current!;
    Object.defineProperty(video, "currentTime", {
      configurable: true,
      writable: true,
      value: 12,
    });
    Object.defineProperty(video, "seekable", {
      configurable: true,
      value: {
        length: 1,
        start: () => 0,
        end: () => 120,
      },
    });
    play.mockClear();
    Object.defineProperty(document, "visibilityState", {
      configurable: true,
      get: () => "visible",
    });
    document.dispatchEvent(new Event("visibilitychange"));
    expect(video.currentTime).toBe(119.75);
    expect(play).toHaveBeenCalled();
  });
});
