// Puente hacia el backend: Python expuesto por PyWebView en `window.pywebview.api`, o la
// versión Rust (Tauri), que recibe todas las llamadas en un único comando `api`.

let apiPromise = null

// Objeto con la misma forma que `window.pywebview.api`: api.metodo(...args) -> Promise.
export function tauriApi(invoke) {
  return new Proxy(
    {},
    {
      get: (_, method) =>
        typeof method === 'string' && method !== 'then'
          ? (...args) => invoke('api', { method, args })
          : undefined,
    },
  )
}

export function getApi(timeoutMs = 4000) {
  if (!apiPromise) {
    apiPromise = new Promise((resolve) => {
      const invoke = window.__TAURI__?.core?.invoke
      if (typeof invoke === 'function') return resolve(tauriApi(invoke))
      if (window.pywebview?.api) return resolve(window.pywebview.api)
      const onReady = () => resolve(window.pywebview?.api ?? null)
      window.addEventListener('pywebviewready', onReady, { once: true })
      setTimeout(() => {
        window.removeEventListener('pywebviewready', onReady)
        resolve(window.pywebview?.api ?? null)
      }, timeoutMs)
    })
  }
  return apiPromise
}

async function call(method, ...args) {
  const api = await getApi()
  if (!api || typeof api[method] !== 'function') {
    return { ok: false, error: 'no_backend' }
  }
  try {
    const result = await api[method](...args)
    return result ?? { ok: false, cancelled: true }
  } catch (err) {
    return { ok: false, error: 'generic', detail: String(err?.message ?? err) }
  }
}

function fileToBase64(file) {
  return new Promise((resolve, reject) => {
    const reader = new FileReader()
    reader.onload = () => resolve(String(reader.result))
    reader.onerror = () => reject(reader.error)
    reader.readAsDataURL(file)
  })
}

export const backend = {
  info: () => call('get_app_info'),
  openFileDialog: () => call('open_file_dialog'),
  // Lotes: el backend procesa en un hilo secundario; el avance se consulta con getJob.
  startBatchPaths: (paths, options) => call('start_batch', paths.map((path) => ({ path })), options),
  startBatchFiles: async (files, options) => {
    const payload = await Promise.all(
      files.map(async (file) => ({ name: file.name, data: await fileToBase64(file) })),
    )
    return call('start_batch', payload, options)
  },
  getJob: (jobId, known) => call('get_job', jobId, known),
  cancelJob: (jobId) => call('cancel_job', jobId),
  reloadItems: (ids, options) => call('reload_items', ids, options),
  removeItems: (ids) => call('remove_items', ids),
  processText: (text, options) => call('process_text', text, options),
  reprocess: (options, ids = null) => call('reprocess', options, ids),
  // Vista "todo junto": los documentos indicados anonimizados como uno solo.
  combineItems: (ids, options) => call('combine_items', ids, options),
  exportFile: (document, fmt, options) => call('export_file', document, fmt, options),
  exportBatch: (documents, fmt, options, genericNames) =>
    call('export_batch', documents, fmt, options, genericNames),
  copy: (text, options, document) => call('copy_to_clipboard', text, options, document ?? null),
  // Semáforo: revisión de privacidad de cada resultado, sin valores.
  reviewDocuments: (documents, options) => call('review_documents', documents, options),
}

// Copiar también es una salida: primero el backend verifica el texto (misma segunda capa que al
// exportar). Sólo si lo aprueba se copia: lo hace el backend o, si no tiene portapapeles nativo
// (Tauri), la interfaz copia ese mismo texto. Bloqueo, alerta pendiente o error: no se copia nada.
export async function copyText(text, options, document) {
  let res
  try {
    res = await backend.copy(text, options, document)
  } catch {
    return { ok: false, error: 'clipboard_error' }
  }
  if (!res?.ok) return { ok: false, error: res?.error || 'clipboard_error' }
  if (res.copied) return { ok: true }
  if (!res.approved || !navigator.clipboard?.writeText) return { ok: false, error: 'clipboard_error' }
  try {
    await navigator.clipboard.writeText(text)
    return { ok: true }
  } catch {
    return { ok: false, error: 'clipboard_error' }
  }
}
