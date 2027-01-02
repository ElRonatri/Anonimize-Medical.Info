// Mock de window.pywebview.api (el backend de Python) para las pruebas de interfaz.
// - Las preferencias simulan prefs.json: persisten entre recargas en una clave aparte.
// - Registra las llamadas en window.__calls para verificar qué se copió o exportó.
// - Sin portapapeles del navegador: la copia pasa por el backend simulado.
// - tauri: true expone el mismo mock como la versión Rust (window.__TAURI__.core.invoke).
export function mockBackend(fixture, { prefs = null, tauri = false } = {}) {
  return `(() => {
    const D = ${JSON.stringify(fixture)};
    const KEY = '__mock_prefs_json';
    ${prefs ? `localStorage.setItem(KEY, ${JSON.stringify(JSON.stringify(prefs))});` : ''}
    const load = () => JSON.parse(localStorage.getItem(KEY) || '{}');
    window.__calls = [];
    let pasted = 0;
    const base = {
      get_app_info: async () => D.info,
      get_prefs: async () => ({ ok: true, prefs: load() }),
      set_pref: async (k, v) => { const p = load(); p[k] = v; localStorage.setItem(KEY, JSON.stringify(p)); return { ok: true } },
      process_text: async () => {
        const r = JSON.parse(JSON.stringify(D.process));
        pasted += 1;
        if (pasted > 1) { r.item.id += '-' + pasted; r.result.id = r.item.id; }
        return r;
      },
      // Vista "todo junto": el texto de cada documento bajo su encabezado genérico.
      combine_items: async (ids) => ({ ok: true, result: { ...JSON.parse(JSON.stringify(D.process.result)),
        id: 'combined', ids, documents: ids.length,
        text: ids.map((_, i) => '# Documento ' + (i + 1) + ' de ' + ids.length + '\\n\\n' + D.process.result.text).join('\\n') } }),
      // Copia: lo que responda el backend (window.__copyResult permite simular bloqueos).
      copy_to_clipboard: async () => window.__copyResult || ({ ok: true, approved: true, copied: true }),
      // Semáforo: verde salvo que la prueba fije window.__review (función documento -> revisión).
      review_documents: async (docs) => ({ ok: true, reviews: Object.fromEntries(docs.map((d) => [d.id,
        window.__review ? window.__review(d) : { status: 'green', alerts: [], pages: { 1: 'green' },
          page_counts: { green: 1, yellow: 0, red: 0, gray: 0 }, total_pages: 1, pending_incomplete: [] }])) }),
      export_file: async () => ({ ok: true }),
      export_batch: async () => ({ ok: true, count: 1, folder: 'C:/tmp' }),
    };
    const api = new Proxy(base, { get(t, k) {
      if (k === 'then') return undefined;
      return async (...a) => { window.__calls.push([String(k), a]); return t[k] ? t[k](...a) : { ok: true } };
    }});
    if (${tauri}) {
      window.__TAURI__ = { core: { invoke: async (cmd, { method, args }) => {
        if (cmd !== 'api') throw new Error('comando desconocido');
        window.__calls.push(['__tauri__', method]);
        return api[method](...args);
      } } };
    } else {
      window.pywebview = { api };
    }
    try { Object.defineProperty(navigator, 'clipboard', { value: undefined, configurable: true }) } catch {}
  })()`
}

export async function newPage(browser, url, fixture, options = {}) {
  const { scheme = 'light', locale = 'es-CL', prefs = null, tauri = false } = options
  const ctx = await browser.newContext({ locale, colorScheme: scheme, viewport: { width: 1280, height: 860 }, deviceScaleFactor: 2 })
  const external = []
  ctx.on('request', (r) => { if (!r.url().startsWith(url)) external.push(r.url()) })
  await ctx.addInitScript(mockBackend(fixture, { prefs, tauri }))
  const page = await ctx.newPage()
  page.external = external
  return { ctx, page }
}

export async function anonymizeSample(page) {
  await page.click('[data-testid=option-paste]')
  await page.fill('[data-testid=paste-text]', 'Paciente: María José González Pérez')
  await page.click('[data-testid=anonymize-text]')
  await page.waitForSelector('[data-testid=copy-result]')
  // Copiar y exportar esperan a que termine la verificación de privacidad.
  await page.waitForSelector('[data-testid=review-panel]:not([data-status=checking])')
}
