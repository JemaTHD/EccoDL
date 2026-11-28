<script lang="ts">
  // Boutons de fenêtre façon macOS, comme dans Ecco : rouge ferme, orange réduit.
  import { windowAction } from "../api";
  import { t } from "../i18n/index.svelte";

  let focused = $state(true);
</script>

<svelte:window onfocus={() => (focused = true)} onblur={() => (focused = false)} />

<div class="lights" class:blurred={!focused} role="group" aria-label={t("win.group")}>
  <button class="l close" aria-label={t("win.close")} title={t("win.close")} onclick={() => windowAction("close")}>
    <svg viewBox="0 0 12 12" aria-hidden="true"><path d="M3.6 3.6l4.8 4.8M8.4 3.6L3.6 8.4" /></svg>
  </button>
  <button class="l min" aria-label={t("win.minimize")} title={t("win.minimize")} onclick={() => windowAction("minimize")}>
    <svg viewBox="0 0 12 12" aria-hidden="true"><path d="M3 6h6" /></svg>
  </button>
</div>

<style>
  .lights {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 6px 4px;
  }
  .l {
    --c: #ff5f57;
    --edge: rgba(0, 0, 0, .18);
    --glyph: rgba(77, 0, 0, .78);
    position: relative;
    width: 13px;
    height: 13px;
    border-radius: 50%;
    padding: 0;
    display: grid;
    place-items: center;
    background:
      radial-gradient(circle at 50% 28%, rgba(255, 255, 255, .38), rgba(255, 255, 255, 0) 58%),
      var(--c);
    box-shadow:
      inset 0 0 0 .5px var(--edge),
      0 1px 2px rgba(0, 0, 0, .28);
    transition: background .2s, filter .15s, transform .12s;
  }
  .min  { --c: #febc2e; --glyph: rgba(153, 87, 0, .85); }

  .l svg { width: 9px; height: 9px; opacity: 0; transition: opacity .12s; }
  .l svg path { fill: none; stroke: var(--glyph); stroke-width: 1.3; stroke-linecap: round; }

  /* Symboles visibles au survol du groupe entier, comme sur macOS. */
  .lights:hover svg,
  .l:focus-visible svg { opacity: 1; }
  .l:active { filter: brightness(.82); transform: scale(.94); }
  .l:focus-visible { outline: 2px solid rgba(255, 255, 255, .55); outline-offset: 2px; }

  /* Discret par défaut : pastilles grises translucides, les couleurs reviennent au survol du groupe. */
  .lights:not(:hover):not(:focus-within) .l {
    background: rgba(255, 255, 255, .16);
    box-shadow: inset 0 0 0 .5px rgba(255, 255, 255, .12);
  }
  .blurred:not(:hover) .l { opacity: .7; }
</style>
