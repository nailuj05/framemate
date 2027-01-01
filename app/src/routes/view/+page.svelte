<script lang="ts">
  // Live headset view (lib/player.ts: WebCodecs for low latency, MSE as the fallback).
  // The agent only captures while someone watches, so leaving this page stops it.
  import { onDestroy, onMount } from "svelte";
  import { pushState } from "$app/navigation";
  import { page } from "$app/state";
  import { agent } from "$lib/agent.svelte";
  import Icon from "$lib/components/Icon.svelte";
  import Row from "$lib/components/Row.svelte";
  import Section from "$lib/components/Section.svelte";
  import { startPlayer, type PlayerMode } from "$lib/player";
  import { startAudio } from "$lib/audio";

  let video: HTMLVideoElement;
  let canvas: HTMLCanvasElement;
  let status = $state("Connecting…");
  let mode = $state<PlayerMode | null>(null);
  let player: ReturnType<typeof startPlayer> | undefined;
  // Audio is opt-in
  let audioOn = $state(false);
  let audioStatus = $state("");
  let audioContext: AudioContext | undefined;
  let audio: { close(): void } | undefined;
  const stats = $derived(agent.state?.stream);
  // Opt-in on the Frame's side: the circle is drawn into the one picture every viewer gets.
  const gaze = $derived(agent.state?.gaze);
  const gazeText = $derived.by(() => {
    if (!gaze?.enabled) return "Off";
    switch (gaze.status) {
      case "tracking":
        return "On";
      case "no_eyes":
        return "On (no eyes found)";
      case "unsupported":
      case "error":
        return gaze.detail ?? "Unavailable";
      default:
        return "Starting…";
    }
  });
  const fullscreen = $derived(!!page.state.fullscreen);

  // Fullscreen is shallow history entry
  function enterFullscreen() {
    pushState("", { fullscreen: true });
  }

  function applyFullscreen(enabled: boolean) {
    if (window.FrameMateAndroid) {
      window.FrameMateAndroid.setFullscreen(enabled);
    } else if (enabled && !document.fullscreenElement) {
      document.documentElement.requestFullscreen?.().catch(() => {});
    } else if (!enabled && document.fullscreenElement) {
      document.exitFullscreen().catch(() => {});
    }
  }

  $effect(() => applyFullscreen(fullscreen));

  // Leaving browser fullscreen via Esc: drop our history entry too.
  function onFullscreenChange() {
    if (!document.fullscreenElement && page.state.fullscreen) history.back();
  }

  function play() {
    player?.close();
    player = startPlayer({
      url: agent.socketUrl("/api/stream/ws"),
      video,
      canvas,
      onStatus: text => (status = text),
      onMode: m => (mode = m),
    });
  }

  function listen() {
    audio?.close();
    audioStatus = "Connecting…";
    audio = startAudio({
      url: agent.socketUrl("/api/stream/audio/ws"),
      context: audioContext!,
      onStatus: text => (audioStatus = text),
    });
  }

  function toggleGaze() {
    player?.send(gaze?.enabled ? "gaze off" : "gaze on");
  }

  function toggleAudio() {
    audioOn = !audioOn;
    if (audioOn) {
      audioContext ??= new AudioContext({ latencyHint: "interactive" });
      audioContext.resume().catch(() => {});
      listen();
    } else {
      audio?.close();
      audio = undefined;
      audioStatus = "";
      audioContext?.suspend().catch(() => {});
    }
  }

  // In the background the socket dies or, worse, keeps the Frame capturing for nobody:
  // stop it, and start fresh (new keyframe, no stale buffer) when the app comes back.
  function onVisibilityChange() {
    player?.close();
    player = undefined;
    audio?.close();
    audio = undefined;
    if (document.visibilityState === "visible") {
      status = "Connecting…";
      play();
      if (audioOn) {
        audioContext?.resume().catch(() => {});
        listen();
      }
    }
  }

  onMount(play);
  onDestroy(() => {
    if (fullscreen) applyFullscreen(false);
    player?.close();
    audio?.close();
    audioContext?.close().catch(() => {});
  });
</script>

<svelte:document onfullscreenchange={onFullscreenChange} onvisibilitychange={onVisibilityChange} />

<div class="page mirror">
<div class="player" class:fullscreen>
  <video bind:this={video} autoplay muted playsinline hidden></video>
  <canvas bind:this={canvas} hidden></canvas>
  {#if status}<div class="overlay">{status}</div>{/if}
  <button class="control sound" onclick={toggleAudio} aria-label={audioOn ? "Mute" : "Play sound"} aria-pressed={audioOn}>
    <Icon name={audioOn ? "volume" : "volume-off"} size={22} />
  </button>
  {#if gaze}
    <button class="control gaze" onclick={toggleGaze} aria-label={gaze.enabled ? "Hide gaze highlight" : "Show gaze highlight"} aria-pressed={gaze.enabled}>
      <Icon name={gaze.enabled ? "eye" : "eye-off"} size={22} />
    </button>
  {/if}
  {#if fullscreen}
    <button class="control exit" onclick={() => history.back()} aria-label="Exit fullscreen">
      <Icon name="back" size={22} />
    </button>
  {:else}
    <button class="control enter" onclick={enterFullscreen} aria-label="Fullscreen">
      <svg viewBox="0 0 36 36" width="22" height="22" fill="currentColor" aria-hidden="true">
        <path d="M4 4h11v4H8v7H4zM21 4h11v11h-4V8h-7zM4 21h4v7h7v4H4zM28 21h4v11H21v-4h7z" />
      </svg>
    </button>
  {/if}
</div>

<div class="stats">
<Section title="Mirroring">
  <Row label="Resolution" value={stats ? `${stats.width}×${stats.height}` : null} />
  <Row label="Frame rate" value={stats ? `${stats.fps.toFixed(0)} fps (headset ${stats.source_fps.toFixed(0)})` : null} />
  <Row label="Bitrate" value={stats ? `${(stats.kbit_per_sec / 1000).toFixed(1)} Mbit/s` : null} />
  <Row label="Viewers" value={stats?.viewers} />
  <Row label="Audio" value={audioOn ? audioStatus || "On" : "Off"} />
  {#if gaze}<Row label="Gaze highlight" value={gazeText} />{/if}
  <Row label="Player" value={mode === "webcodecs" ? "WebCodecs (low latency)" : mode === "mse" ? "Media Source (buffered)" : null} />
</Section>
<p class="hint muted">Mirroring only runs while someone watches. A sleeping headset shows black frames.</p>
{#if gaze?.enabled}<p class="hint muted">The gaze highlight shows every viewer where the wearer is looking.</p>{/if}
</div>
</div>

<style>
  .player {
    position: relative;
    background: #000;
    aspect-ratio: 16 / 9;
  }
  video,
  canvas {
    width: 100%;
    height: 100%;
    display: block;
    object-fit: contain;
  }
  [hidden] {
    display: none;
  }
  .player.fullscreen {
    position: fixed;
    inset: 0;
    z-index: 10;
    aspect-ratio: auto;
  }
  .control {
    position: absolute;
    display: grid;
    place-items: center;
    width: 44px;
    height: 44px;
    border: 0;
    border-radius: 2px;
    background: rgb(0 0 0 / 0.5);
    color: #fff;
  }
  .enter {
    right: 8px;
    bottom: 8px;
  }
  .sound {
    left: 8px;
    bottom: 8px;
  }
  .gaze {
    left: 60px;
    bottom: 8px;
  }
  .exit {
    left: 12px;
    top: 12px;
  }
  .overlay {
    position: absolute;
    inset: 0;
    display: grid;
    place-items: center;
    color: var(--muted);
  }
  .hint {
    padding: 12px var(--gutter);
    font-size: 13px;
  }
  /* Desktop: the picture takes the room, the numbers sit beside it. */
  @media (min-width: 900px) {
    .page.mirror {
      display: grid;
      grid-template-columns: minmax(0, 1fr) 320px;
      gap: 28px;
      align-items: start;
    }
    .player:not(.fullscreen) {
      margin-top: 20px;
      max-height: calc(100dvh - 140px);
      border: 1px solid var(--divider);
    }
    .hint {
      padding: 12px 0;
    }
  }
</style>
