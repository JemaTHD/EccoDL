<script lang="ts">
  import { Languages, Check } from "@lucide/svelte";
  import { i18n, LANGUAGES, setLang, t, type Lang } from "../i18n/index.svelte";

  let open = $state(false);
  const current = $derived(LANGUAGES.find((l) => l.code === i18n.lang)!);

  function pick(code: Lang) {
    setLang(code);
    open = false;
  }
</script>

<svelte:window onkeydown={(e) => e.key === "Escape" && (open = false)} />

<div class="wrap">
  <button class="btn" class:on={open} onclick={() => (open = !open)} title={t("lang.title")} aria-label={t("lang.title")} aria-expanded={open}>
    <Languages size={15} />
    <span>{current.code.toUpperCase()}</span>
  </button>
  {#if open}
    <button class="scrim" aria-label={t("common.cancel")} onclick={() => (open = false)}></button>
    <div class="menu glass glass-edge" role="radiogroup" aria-label={t("lang.title")}>
      {#each LANGUAGES as l (l.code)}
        <button class="lang" class:on={l.code === i18n.lang} role="radio" aria-checked={l.code === i18n.lang} lang={l.code} dir={l.rtl ? "rtl" : "ltr"} onclick={() => pick(l.code)}>
          <span class="native">{l.name}</span>
          <span class="en">{l.english}</span>
          {#if l.code === i18n.lang}<span class="tick"><Check size={13} strokeWidth={2.4} /></span>{/if}
        </button>
      {/each}
    </div>
  {/if}
</div>

<style>
  .wrap { position: relative; }
  .btn { display: inline-flex; align-items: center; gap: 6px; height: 28px; padding: 0 10px; border-radius: 999px; font-size: 11.5px; font-weight: 700; color: var(--text-2); background: rgba(0,0,0,.22); transition: background .2s, color .2s; }
  .btn:hover, .btn.on { background: rgba(255,255,255,.14); color: var(--text); }
  .scrim { position: fixed; inset: 0; z-index: 20; background: transparent; cursor: default; }
  .menu { position: absolute; top: 36px; inset-inline-end: 0; z-index: 21; width: 340px; padding: 8px; border-radius: 18px; display: grid; grid-template-columns: 1fr 1fr; gap: 6px; background: rgba(36, 36, 44, .92); }
  .lang { position: relative; display: flex; flex-direction: column; align-items: flex-start; gap: 2px; padding: 9px 12px; border-radius: 12px; text-align: start; border: 1px solid transparent; transition: background .15s; }
  .lang:hover { background: rgba(255,255,255,.08); }
  .lang.on { background: rgba(255,255,255,.12); border-color: rgba(255,255,255,.3); }
  .native { font-size: 14px; font-weight: 650; }
  .en { font-size: 11.5px; color: var(--text-2); }
  .tick { position: absolute; top: 9px; inset-inline-end: 9px; width: 20px; height: 20px; border-radius: 50%; display: grid; place-items: center; background: var(--accent); }
</style>
