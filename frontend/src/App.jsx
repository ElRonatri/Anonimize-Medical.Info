import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { CircleCheck, EyeOff, Info, Lock, TriangleAlert, Undo2, X } from 'lucide-react'
import Header from './components/Header.jsx'
import InputPanel from './components/InputPanel.jsx'
import OptionsPanel from './components/OptionsPanel.jsx'
import ResultPanel from './components/ResultPanel.jsx'
import EntitiesPanel from './components/EntitiesPanel.jsx'
import JobProgress from './components/JobProgress.jsx'
import CensorPanel from './components/CensorPanel.jsx'
import ReviewPanel from './components/ReviewPanel.jsx'
import ResponsibleUseDialog from './components/ResponsibleUseDialog.jsx'
import { backend, copyText, getApi } from './api.js'
import { useI18n } from './i18n.jsx'
import { loadPref, savePref } from './storage.js'

const DEFAULT_OPTIONS = {
  language: 'auto',
  output_format: 'markdown',
  replacement_style: 'numbered',
  anonymize_professionals: false,
  anonymize_all_dates: false,
  anonymize_addresses: true,
  remove_repeated: true,
  page_markers: true,
  region: 'general',
  aggressive_numbers: false,
  ocr_mode: 'auto',
  ocr_engine: 'auto',
  max_workers: 'auto',
  ner: false,
  ner_orgs: false,
  ner_threshold: 0.8,
  custom_terms: [],
  only_custom: false,
  whitelist: [],
  pdf_dpi: 200,
  pdf_labels: true,
  pdf_mode: 'rebuilt', // privacidad estricta: PDF nuevo con el texto anonimizado
}

// Documento que proviene de un PDF (se puede recrear censurado página por página).
const isPdfItem = (item) => item?.kind === 'file' && /\.pdf$/i.test(item?.name || '')

const POLL_MS = 250
const UNDO_MS = 10_000

// Privacidad: las preferencias se guardan (prefs.json, vía backend), pero NUNCA los términos a
// ocultar (suelen ser nombres de pacientes): sólo viven durante la sesión. El backend además
// descarta cualquier clave que no esté en su lista (backend/appdata.py).
function persistable({ custom_terms: _sessionOnly, only_custom: _sessionMode, ...rest }) {
  return rest
}

function initialTheme() {
  const saved = loadPref('theme')
  if (saved === 'dark' || saved === 'light') return saved
  return window.matchMedia?.('(prefers-color-scheme: dark)').matches ? 'dark' : 'light'
}

const ocrKeyOf = (o) => `${o.ocr_mode}|${o.ocr_engine}`

function BatchReview({ counts }) {
  const { t } = useI18n()
  const parts = [
    ['green', counts.green], ['yellow', counts.yellow], ['red', counts.red], ['gray', counts.gray],
    ['checking', counts.checking], ['notReady', counts.notReady],
  ].filter(([, n]) => n > 0)
  return (
    <p className="px-1 text-xs text-slate-700 dark:text-slate-300" data-testid="batch-review" role="status">
      {t('review.batchTitle')}: {parts.map(([k, n]) => t(`review.batch.${k}`, n)).join(' · ')}
    </p>
  )
}

export default function App() {
  const { t } = useI18n()
  const [theme, setTheme] = useState(initialTheme)
  const [info, setInfo] = useState(null)
  const [backendMissing, setBackendMissing] = useState(false)

  // «Ahorro de recursos»: preferencia propia (el backend la lee para el OCR y al abrir la ventana).
  const [lowResources, setLowResources] = useState(() => loadPref('lowResources', false) === true)
  const [options, setOptions] = useState(() => ({ ...DEFAULT_OPTIONS, ...persistable(loadPref('options', {})) }))
  const [excluded, setExcluded] = useState([])

  const [mode, setMode] = useState('file')
  const [pasteText, setPasteText] = useState('')

  // Documentos: estado por archivo, resultado y texto (editable) por id.
  const [items, setItems] = useState([])
  const [results, setResults] = useState({})
  const [drafts, setDrafts] = useState({})
  const [selectedId, setSelectedId] = useState(null)
  const [job, setJob] = useState(null) // { id, total, completed, current }
  const [updating, setUpdating] = useState(false)

  // Vista "todo junto": opción de la sesión (no se guarda; siempre empieza desactivada). El
  // resultado agrupado se calcula en el backend con un único anonimizador para todos.
  const [combined, setCombined] = useState(false)
  const [combinedResult, setCombinedResult] = useState(null)
  const [combinedDraft, setCombinedDraft] = useState(null) // { text, edited }

  // Semáforo (fase 3): revisión por documento con el verificador del backend. Las decisiones del
  // usuario son de la sesión y valor por valor: «no es un dato personal» (conservar ese valor) y
  // «aceptar sin verificar» (esas páginas de ese documento). Nunca se guardan en preferencias.
  const [reviews, setReviews] = useState({}) // id -> { ...review, text, token }
  const [reviewKeep, setReviewKeep] = useState([])
  // id -> ['2', ...]; en «todo junto», 'combined' -> ['<id>#2', ...]: ligada al documento, no a su
  // posición, para que quitar o reordenar documentos no la traspase a otra página.
  const [acceptedPages, setAcceptedPages] = useState({})

  const [message, setMessage] = useState(null) // { kind: 'error' | 'warning' | 'success', text }
  const [copied, setCopied] = useState(false)
  // Última palabra añadida con clic derecho: se puede deshacer (Ctrl+Z o botón) durante 10 s.
  const [censorUndo, setCensorUndo] = useState(null) // { term, until }
  const [, setTick] = useState(0)

  // Privacidad y uso responsable: diálogo de primer uso (sólo se guarda "no volver a mostrar")
  // y recordatorio, una vez por sesión, al copiar o exportar por primera vez.
  const [dontShowResponsible, setDontShowResponsible] = useState(() => loadPref('responsibleUseDismissed', false) === true)
  const [responsibleOpen, setResponsibleOpen] = useState(() => loadPref('responsibleUseDismissed', false) !== true)
  const reminderShown = useRef(false)

  const resultsRef = useRef(results)
  resultsRef.current = results
  const appliedKey = useRef('') // opciones con las que se calcularon los resultados actuales
  const appliedOcrKey = useRef('')
  const pastedCount = useRef(0)

  // ---------------------------------------------------------------- tema / backend
  useEffect(() => {
    document.documentElement.classList.toggle('dark', theme === 'dark')
    savePref('theme', theme)
  }, [theme])

  useEffect(() => {
    getApi().then((api) => {
      if (!api) return setBackendMissing(true)
      backend.info().then((res) => res && !res.error && setInfo(res))
    })
    const prevent = (e) => e.preventDefault() // soltar fuera de la zona no debe navegar al archivo
    window.addEventListener('dragover', prevent)
    window.addEventListener('drop', prevent)
    return () => {
      window.removeEventListener('dragover', prevent)
      window.removeEventListener('drop', prevent)
    }
  }, [])

  useEffect(() => savePref('options', persistable(options)), [options])

  const requestOptions = useMemo(
    () => ({
      ...options,
      exclude: excluded.flatMap((e) => e.values),
      whitelist: [...(options.whitelist || []), ...reviewKeep],
    }),
    [options, excluded, reviewKeep],
  )
  // max_workers sólo afecta a lotes nuevos: no requiere re-anonimizar lo ya procesado.
  const optionsKey = JSON.stringify({
    ...requestOptions,
    max_workers: undefined,
    pdf_dpi: undefined, // sólo afectan al PDF censurado, no al texto
    pdf_labels: undefined,
    pdf_mode: undefined,
  })

  // ---------------------------------------------------------------- utilidades de estado
  const errorText = useCallback(
    (code) => {
      const key = `errors.${code}`
      return t(key) === key ? t('errors.generic') : t(key)
    },
    [t],
  )

  const mergeItems = useCallback((updates) => {
    if (!updates?.length) return
    const byId = Object.fromEntries(updates.map((u) => [u.id, u]))
    setItems((prev) => prev.map((it) => (byId[it.id] ? { ...it, ...byId[it.id] } : it)))
  }, [])

  const applyResults = useCallback((map) => {
    const entries = Object.entries(map || {}).filter(([, r]) => r?.ok)
    if (!entries.length) return
    setResults((prev) => ({ ...prev, ...Object.fromEntries(entries) }))
    setDrafts((prev) => ({
      ...prev,
      ...Object.fromEntries(entries.map(([id, r]) => [id, { text: r.text, edited: false }])),
    }))
  }, [])

  // ---------------------------------------------------------------- lotes
  const startJob = useCallback(
    (res, { append }) => {
      if (!res?.ok) {
        setMessage({ kind: 'error', text: errorText(res?.error) })
        return
      }
      appliedKey.current = optionsKey
      appliedOcrKey.current = ocrKeyOf(options)
      if (append) {
        setItems((prev) => [...prev, ...res.items.map((i) => ({ ...i, kind: 'file' }))])
        setSelectedId((cur) => cur ?? res.items[0]?.id ?? null)
      } else {
        mergeItems(res.items)
      }
      setJob({ id: res.job_id, total: res.items.length, completed: 0, current: null })
    },
    [errorText, mergeItems, optionsKey, options],
  )

  const pickFiles = async () => {
    const paths = await backend.openFileDialog()
    if (paths?.error) return setMessage({ kind: 'error', text: errorText(paths.error) })
    if (!Array.isArray(paths) || !paths.length) return
    setMessage(null)
    startJob(await backend.startBatchPaths(paths, requestOptions), { append: true })
  }

  const dropFiles = async (files) => {
    setMessage(null)
    startJob(await backend.startBatchFiles(files, requestOptions), { append: true })
  }

  const submitText = async () => {
    const res = await backend.processText(pasteText, requestOptions)
    if (!res?.ok) return setMessage({ kind: 'error', text: errorText(res?.error) })
    pastedCount.current += 1
    appliedKey.current = optionsKey
    setItems((prev) => [...prev, { ...res.item, name: t('pastedText', pastedCount.current), kind: 'text' }])
    applyResults({ [res.item.id]: res.result })
    setSelectedId(res.item.id)
    setMessage(null)
  }

  // Consulta periódica del avance mientras el backend procesa en su hilo secundario.
  useEffect(() => {
    if (!job?.id) return undefined
    let stopped = false
    let timer
    const tick = async () => {
      const state = await backend.getJob(job.id, Object.keys(resultsRef.current))
      if (stopped) return
      if (!state?.ok) {
        setJob(null)
        return
      }
      mergeItems(state.items)
      applyResults(state.results)
      if (state.done) {
        setJob(null)
        const errors = state.items.filter((i) => i.status === 'error').length
        const done = state.items.filter((i) => i.status === 'done').length
        if (state.items.length > 1 || errors) {
          setMessage(
            errors
              ? { kind: 'warning', text: `${t('jobDone', done)} · ${errors} ${t('status.error').toLowerCase()}` }
              : { kind: 'success', text: t('jobDone', done) },
          )
        }
        return
      }
      setJob((j) =>
        j?.id === job.id
          ? {
              ...j,
              total: state.total,
              completed: state.completed,
              current: state.current,
              active: state.active,
              workers: state.workers,
              mode: state.mode,
              eta_seconds: state.eta_seconds,
            }
          : j,
      )
      timer = setTimeout(tick, POLL_MS)
    }
    timer = setTimeout(tick, 80)
    return () => {
      stopped = true
      clearTimeout(timer)
    }
  }, [job?.id, mergeItems, applyResults, t])

  // Al cambiar opciones: re-anonimizar en memoria (ms) o, si cambió el OCR, releer archivos.
  const hasDone = items.some((i) => i.status === 'done')
  useEffect(() => {
    if (job || !hasDone || optionsKey === appliedKey.current) return undefined
    const timer = setTimeout(async () => {
      const ocrKey = ocrKeyOf(options)
      const fileIds = items.filter((i) => i.kind === 'file' && i.status === 'done').map((i) => i.id)
      if (ocrKey !== appliedOcrKey.current && fileIds.length) {
        startJob(await backend.reloadItems(fileIds, requestOptions), { append: false })
        return
      }
      appliedOcrKey.current = ocrKey
      appliedKey.current = optionsKey
      setUpdating(true)
      const res = await backend.reprocess(requestOptions)
      setUpdating(false)
      if (res?.ok) applyResults(res.results)
      else setMessage({ kind: 'error', text: errorText(res?.error) })
    }, 150)
    return () => clearTimeout(timer)
  }, [optionsKey, job, hasDone]) // eslint-disable-line react-hooks/exhaustive-deps

  const cancelJob = () => {
    if (!job) return
    setJob((j) => (j ? { ...j, cancelling: true } : j))
    backend.cancelJob(job.id)
  }

  const removeItem = (id) => {
    backend.removeItems([id])
    setItems((prev) => {
      const next = prev.filter((i) => i.id !== id)
      if (selectedId === id) setSelectedId(next[0]?.id ?? null)
      return next
    })
    setResults(({ [id]: _r, ...rest }) => rest)
    setDrafts(({ [id]: _d, ...rest }) => rest)
    setAcceptedPages(({ [id]: _a, ...rest }) => ({
      ...rest, ...(rest.combined ? { combined: rest.combined.filter((p) => !p.startsWith(`${id}#`)) } : {}),
    }))
  }

  // Aceptar páginas sin verificar: se suman a las ya aceptadas. En «todo junto» la etiqueta «2:3»
  // (documento 2, página 3) se guarda como «<id del documento 2>#3».
  const acceptPages = (pages) => {
    const union = (a, b) => [...new Set([...(a || []), ...b])]
    if (!showCombined) {
      setAcceptedPages((prev) => ({ ...prev, [selectedId]: union(prev[selectedId], pages) }))
      return
    }
    const ids = combinedResult?.ids ?? []
    const bound = pages.map((label) => {
      const [n, p] = String(label).includes(':') ? String(label).split(':') : ['1', String(label)]
      return ids[Number(n) - 1] ? `${ids[Number(n) - 1]}#${p}` : null
    }).filter(Boolean)
    setAcceptedPages((prev) => ({ ...prev, combined: union(prev.combined, bound) }))
  }

  const clearAll = () => {
    backend.removeItems(items.map((i) => i.id))
    setCombined(false)
    setItems([])
    setResults({})
    setDrafts({})
    setSelectedId(null)
    setExcluded([])
    setReviews({})
    setReviewKeep([])
    setAcceptedPages({})
    setMessage(null)
  }

  // ---------------------------------------------------------------- todo junto
  const doneItems = items.filter((i) => results[i.id])
  const canCombine = doneItems.length > 1
  const showCombined = combined && canCombine
  const combinedIdsKey = doneItems.map((i) => i.id).join(',')

  // Se recalcula al activarla, al cambiar los documentos terminados o las opciones (no durante un lote).
  useEffect(() => {
    if (!showCombined || job) return undefined
    let stale = false
    const timer = setTimeout(async () => {
      setUpdating(true)
      const res = await backend.combineItems(combinedIdsKey.split(','), requestOptions)
      setUpdating(false)
      if (stale) return
      if (res?.ok) {
        setCombinedResult(res.result)
        setCombinedDraft({ text: res.result.text, edited: false })
      } else {
        setMessage({ kind: 'error', text: errorText(res?.error) })
      }
    }, 150)
    return () => {
      stale = true
      clearTimeout(timer)
    }
  }, [showCombined, job, combinedIdsKey, optionsKey]) // eslint-disable-line react-hooks/exhaustive-deps

  useEffect(() => {
    if (showCombined) return
    setCombinedResult(null)
    setCombinedDraft(null)
  }, [showCombined])

  // Elegir un archivo de la lista vuelve a la vista de ese documento.
  const selectItem = (id) => {
    setCombined(false)
    setSelectedId(id)
  }

  // ---------------------------------------------------------------- acciones sobre el resultado
  const selected = showCombined ? null : (items.find((i) => i.id === selectedId) ?? null)
  const result = showCombined ? combinedResult : selected ? results[selected.id] : null
  const draft = showCombined ? combinedDraft : selected ? drafts[selected.id] : null

  const docPayload = (item) => {
    const { text: _text, ...meta } = results[item.id] || {}
    return {
      id: item.id, name: item.name, text: drafts[item.id]?.text ?? '', edited: !!drafts[item.id]?.edited, meta,
      accept_incomplete: acceptedPages[item.id] || [],
    }
  }

  // El backend reconoce el resultado agrupado por `ids` (los documentos, en el orden de la lista).
  const combinedPayload = () => {
    const { text: _text, ids, ...meta } = combinedResult || {}
    return {
      id: 'combined', ids: ids ?? [], name: '', text: combinedDraft?.text ?? '', edited: !!combinedDraft?.edited, meta,
      accept_incomplete: acceptedPages.combined || [],
    }
  }

  // ---------------------------------------------------------------- semáforo
  // Se vuelve a verificar tras cualquier cambio: edición del texto, palabras a ocultar, valores
  // conservados, páginas aceptadas o nuevas opciones. Mientras tanto el estado es «verificando».
  const tokenOf = (payload) =>
    JSON.stringify([payload.text, payload.ids ?? null, payload.accept_incomplete, requestOptions.whitelist])
  const reviewPayloads = () => [...doneItems.map(docPayload), ...(showCombined && combinedResult ? [combinedPayload()] : [])]
  const reviewKey = JSON.stringify(reviewPayloads().map((p) => [p.id, tokenOf(p)]))
  useEffect(() => {
    if (job) return undefined
    let stale = false
    const timer = setTimeout(async () => {
      const payloads = reviewPayloads()
      if (!payloads.length) return
      const res = await backend.reviewDocuments(payloads, requestOptions)
      if (stale) return
      const next = {}
      for (const p of payloads) {
        const r = res?.ok ? res.reviews?.[p.id] : null
        // Sin respuesta válida: rojo (nunca verde por un error).
        next[p.id] = { ...(r || { status: 'red', alerts: [], error: true }), text: p.text, token: tokenOf(p) }
      }
      setReviews((prev) => ({ ...prev, ...next }))
    }, 250)
    return () => {
      stale = true
      clearTimeout(timer)
    }
  }, [reviewKey, job]) // eslint-disable-line react-hooks/exhaustive-deps

  const freshReview = (payload) => {
    const r = reviews[payload.id]
    return r && r.token === tokenOf(payload) ? r : null
  }

  // Motivo por el que no se puede copiar ni exportar (o null si está en verde).
  const blockReason = (review) => {
    if (!review) return t('review.blocked.checking')
    return review.status === 'green' ? null : t(`review.blocked.${review.status}`)
  }

  const batchState = () => {
    const counts = { green: 0, yellow: 0, red: 0, gray: 0, checking: 0, notReady: 0 }
    for (const item of items) {
      if (!results[item.id]) {
        counts.notReady += 1
        continue
      }
      const r = freshReview(docPayload(item))
      counts[r ? r.status : 'checking'] += 1
    }
    return counts
  }

  const closeResponsible = (dontShowAgain) => {
    setResponsibleOpen(false)
    setDontShowResponsible(dontShowAgain)
    savePref('responsibleUseDismissed', !!dontShowAgain)
  }

  // Devuelve el recordatorio la primera vez en la sesión (y null después).
  const takeReminder = () => {
    if (reminderShown.current) return null
    reminderShown.current = true
    return t('reviewReminder')
  }

  const currentPayload = () => (showCombined ? combinedPayload() : selected ? docPayload(selected) : null)

  const copy = async () => {
    if (!draft) return
    const payload = currentPayload()
    const reason = payload && blockReason(freshReview(payload))
    if (reason) return setMessage({ kind: 'error', text: reason })
    // con el documento, el backend también cruza el texto copiado con su original
    const res = await copyText(draft.text, requestOptions, payload)
    if (res.ok) {
      const reminder = takeReminder()
      if (reminder) setMessage({ kind: 'info', text: reminder })
      setCopied(true)
      setTimeout(() => setCopied(false), 1800)
    } else {
      setMessage({ kind: 'error', text: errorText(res.error) })
    }
  }

  // Informe del PDF censurado: lo que el usuario debe revisar (sin valores, sólo marcadores).
  const pdfReportMessage = (report, prefix) => {
    const rebuilt = report.mode === 'rebuilt'
    const notes = [prefix, t(rebuilt ? 'pdfRebuiltSaved' : 'pdfSaved', report.redactions ?? 0, report.pages ?? 0)]
    let kind = 'success'
    const unverified = report.pages_unverified?.length ?? report.pages_unverified ?? 0
    const withoutText = report.pages_without_text?.length ?? 0
    if (unverified + withoutText > 0) {
      notes.push(t('pdfUnverifiedPages', unverified + withoutText))
      kind = 'warning'
    }
    if (report.manual_review) {
      notes.push(t('pdfManualReview'))
      kind = 'warning'
    }
    if (report.unlocated?.length) {
      notes.push(t('pdfUnlocated', report.unlocated.join(', ')))
      kind = 'warning'
    }
    if (report.page_errors?.length || report.page_errors > 0) {
      notes.push(t('pdfPageErrors'))
      kind = 'warning'
    }
    if (report.edited_ignored) {
      notes.push(t('pdfEditedIgnored'))
      kind = 'warning'
    }
    if (report.annotations_removed) notes.push(t('pdfAnnotationsRemoved', report.annotations_removed))
    const reminder = takeReminder()
    if (reminder) notes.push(reminder)
    return { kind, text: notes.filter(Boolean).join(' ') }
  }

  const exportOne = async (fmt) => {
    if (!result || (!selected && !showCombined)) return
    const payload = showCombined ? combinedPayload() : docPayload(selected)
    const reason = blockReason(freshReview(payload))
    if (reason) return setMessage({ kind: 'error', text: reason })
    const res = await backend.exportFile(payload, fmt, requestOptions)
    if (res?.ok && fmt === 'pdf' && res.report) {
      setMessage(pdfReportMessage(res.report, res.report.skipped ? t('pdfSkippedCombined', res.report.skipped) : ''))
    } else if (res?.ok) {
      const reminder = takeReminder()
      if (reminder) setMessage({ kind: 'info', text: reminder })
    } else if (!res?.cancelled) setMessage({ kind: 'error', text: errorText(res?.error) })
  }

  const exportAll = async (fmt, generic) => {
    // El lote nunca se exporta omitiendo documentos en silencio: todos listos y en verde, o nada.
    const counts = batchState()
    if (counts.notReady) return setMessage({ kind: 'error', text: t('review.batchNotReady', counts.notReady) })
    const blocked = counts.yellow + counts.red + counts.gray + counts.checking
    if (blocked) return setMessage({ kind: 'error', text: t('review.batchBlocked', blocked) })
    const res = await backend.exportBatch(doneItems.map(docPayload), fmt, requestOptions, generic)
    if (res?.ok && fmt === 'pdf' && res.report) {
      const skipped = res.skipped ? t('pdfSkipped', res.skipped) : ''
      setMessage(pdfReportMessage(res.report, `${t('exportedMany', res.count)} ${res.folder} ${skipped}`.trim()))
    } else if (res?.ok) {
      const reminder = takeReminder()
      const done = `${t('exportedMany', res.count)} ${res.folder}`
      setMessage({ kind: 'success', text: reminder ? `${done} ${reminder}` : done })
    }
    else if (!res?.cancelled) setMessage({ kind: 'error', text: errorText(res?.error) })
  }

  // ---------------------------------------------------------------- censurar desde la selección
  const addCensorTerm = (term) => {
    const key = term.toLocaleLowerCase()
    if ((options.custom_terms || []).some((w) => w.toLocaleLowerCase() === key)) {
      setMessage({ kind: 'info', text: t('censorAlready', term) })
      return
    }
    setOptions((o) => ({ ...o, custom_terms: [...(o.custom_terms || []), term] }))
    setCensorUndo({ term, until: Date.now() + UNDO_MS })
    setMessage(null)
  }

  const undoCensorTerm = useCallback(() => {
    if (!censorUndo || Date.now() > censorUndo.until) return
    const { term } = censorUndo
    setOptions((o) => {
      const list = [...(o.custom_terms || [])]
      const index = list.lastIndexOf(term)
      if (index >= 0) list.splice(index, 1)
      return { ...o, custom_terms: list }
    })
    setCensorUndo(null)
    setMessage({ kind: 'info', text: t('censorUndone', term) })
  }, [censorUndo, t])

  // Cuenta regresiva y caducidad del "deshacer".
  useEffect(() => {
    if (!censorUndo) return undefined
    const timer = setInterval(() => {
      if (Date.now() > censorUndo.until) setCensorUndo(null)
      else setTick((n) => n + 1)
    }, 250)
    return () => clearInterval(timer)
  }, [censorUndo])

  // Ctrl+Z (Cmd+Z) fuera de los campos de texto: en ellos sigue siendo el deshacer normal.
  useEffect(() => {
    if (!censorUndo) return undefined
    const onKey = (e) => {
      if (!(e.ctrlKey || e.metaKey) || e.shiftKey || e.altKey || e.key.toLowerCase() !== 'z') return
      const el = e.target
      if (el instanceof HTMLElement && (el.isContentEditable || ['INPUT', 'TEXTAREA', 'SELECT'].includes(el.tagName))) return
      e.preventDefault()
      undoCensorTerm()
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [censorUndo, undoCensorTerm])

  const exclude = (entity) => setExcluded((list) => [...list, { category: entity.category, values: entity.values }])
  const restore = (index) => setExcluded((list) => list.filter((_, i) => i !== index))

  // Avisos del documento seleccionado (OCR, páginas sin texto...).
  const docWarnings = useMemo(() => {
    if (!result) return []
    const list = (result.warnings || [])
      .map((w) => w.split(':')[0])
      .filter((w, i, arr) => arr.indexOf(w) === i)
      .map((w) => t(`warnings.${w}`))
    if (result.ocr_pages) list.push(t('warnings.ocr_used', result.ocr_pages))
    if (options.only_custom) list.unshift(t('censorOnlyWarning'))
    return list
  }, [result, t, options.only_custom])

  const banner = message ?? (docWarnings.length ? { kind: 'warning', text: docWarnings.join(' ') } : null)
  const bannerStyles = {
    error: 'border-rose-200 bg-rose-50 text-rose-800 dark:border-rose-500/30 dark:bg-rose-500/10 dark:text-rose-300',
    warning: 'border-amber-200 bg-amber-50 text-amber-800 dark:border-amber-500/30 dark:bg-amber-500/10 dark:text-amber-300',
    success: 'border-teal-200 bg-teal-50 text-teal-800 dark:border-teal-500/30 dark:bg-teal-500/10 dark:text-teal-300',
    info: 'border-sky-200 bg-sky-50 text-sky-900 dark:border-sky-500/30 dark:bg-sky-500/10 dark:text-sky-100',
  }
  const BannerIcon = banner?.kind === 'success' ? CircleCheck : banner?.kind === 'info' ? Info : TriangleAlert

  // ---------------------------------------------------------------- render
  return (
    <>
    {/* Con el diálogo abierto, el resto de la app queda inerte (ni foco ni lector de pantalla). */}
    <div className="flex h-full flex-col" inert={responsibleOpen || undefined}>
      <Header
        theme={theme}
        onToggleTheme={() => setTheme((v) => (v === 'dark' ? 'light' : 'dark'))}
        version={info?.version}
        onOpenResponsible={() => setResponsibleOpen(true)}
      />

      {backendMissing && (
        <div className="border-b border-amber-200 bg-amber-50 px-5 py-2 text-sm text-amber-800 dark:border-amber-500/30 dark:bg-amber-500/10 dark:text-amber-300">
          {t('browserMode')}
        </div>
      )}

      <main className="grid min-h-0 flex-1 grid-cols-1 gap-4 overflow-auto p-4 lg:grid-cols-[360px_minmax(0,1fr)] lg:overflow-hidden">
        <aside className="space-y-4 lg:min-h-0 lg:overflow-y-auto lg:pr-1">
          <InputPanel
            mode={mode}
            onModeChange={setMode}
            items={items}
            selectedId={showCombined ? null : selectedId}
            onSelect={selectItem}
            reviewStatus={Object.fromEntries(
              items.map((i) => {
                const r = results[i.id] && freshReview(docPayload(i))
                return [i.id, results[i.id] ? (r ? r.status : 'checking') : null]
              }),
            )}
            combined={showCombined}
            canCombine={canCombine}
            doneCount={doneItems.length}
            onCombinedChange={setCombined}
            onRemove={removeItem}
            onClear={clearAll}
            busy={!!job}
            onPickFiles={pickFiles}
            onDropFiles={dropFiles}
            pasteText={pasteText}
            onPasteTextChange={setPasteText}
            onSubmitText={submitText}
          />
          <CensorPanel
            terms={options.custom_terms}
            onlyCustom={!!options.only_custom}
            onApply={(terms) => setOptions((o) => ({ ...o, custom_terms: terms }))}
            onOnlyCustomChange={(v) => setOptions((o) => ({ ...o, only_custom: v }))}
            entities={result?.entities}
          />
          <OptionsPanel
            options={options}
            onChange={setOptions}
            info={info}
            lowResources={lowResources}
            onLowResourcesChange={(v) => {
              setLowResources(v)
              savePref('lowResources', v)
            }}
          />
        </aside>

        <section className="flex min-h-[32rem] flex-col gap-4 lg:min-h-0">
          <JobProgress job={job} items={items} onCancel={cancelJob} />

          {banner && (
            <div
              role={banner.kind === 'error' ? 'alert' : 'status'}
              className={`flex items-start gap-2 rounded-xl border px-3 py-2 text-sm ${bannerStyles[banner.kind]}`}
            >
              <BannerIcon className="mt-0.5 h-4 w-4 shrink-0" />
              <span className="min-w-0 flex-1 break-words">{banner.text}</span>
              {message && (
                <button
                  type="button"
                  onClick={() => setMessage(null)}
                  aria-label={t('dismissMessage')}
                  title={t('dismissMessage')}
                  className="rounded opacity-70 hover:opacity-100 focus:outline-none focus-visible:opacity-100 focus-visible:ring-2 focus-visible:ring-current"
                >
                  <X className="h-4 w-4" aria-hidden />
                </button>
              )}
            </div>
          )}

          {censorUndo && (
            <div
              role="status"
              data-testid="censor-undo"
              className="flex items-center gap-2 rounded-xl border border-teal-200 bg-teal-50 px-3 py-2 text-sm text-teal-900 dark:border-teal-500/30 dark:bg-teal-500/10 dark:text-teal-100"
            >
              <EyeOff className="h-4 w-4 shrink-0" aria-hidden />
              <span className="min-w-0 flex-1 break-words">
                {t('censorAdded', censorUndo.term)}{' '}
                <span className="text-xs opacity-80">
                  {t('censorUndoHint', Math.max(1, Math.ceil((censorUndo.until - Date.now()) / 1000)))}
                </span>
              </span>
              <button
                type="button"
                onClick={undoCensorTerm}
                data-testid="censor-undo-button"
                className="flex shrink-0 items-center gap-1 rounded-lg border border-teal-300 bg-white px-2 py-1 text-xs font-medium text-teal-800 hover:bg-teal-100 focus:outline-none focus-visible:ring-2 focus-visible:ring-teal-600 dark:border-teal-500/40 dark:bg-slate-900 dark:text-teal-200 dark:hover:bg-slate-800"
              >
                <Undo2 className="h-3.5 w-3.5" aria-hidden /> {t('censorUndo')}
              </button>
            </div>
          )}

          {items.length > 1 && <BatchReview counts={batchState()} />}

          {result && draft && (
            <ReviewPanel
              review={freshReview(currentPayload() || {})}
              checking={!freshReview(currentPayload() || {})}
              text={draft.text}
              onHide={addCensorTerm}
              onKeep={(value) => setReviewKeep((list) => (list.includes(value) ? list : [...list, value]))}
              onAcceptPages={acceptPages}
            />
          )}

          <ResultPanel
            result={result}
            title={showCombined ? t('combinedTitle', doneItems.length) : result ? selected?.name : null}
            text={draft?.text ?? ''}
            onTextChange={(v) =>
              showCombined
                ? setCombinedDraft({ text: v, edited: true })
                : setDrafts((prev) => ({ ...prev, [selectedId]: { text: v, edited: true } }))
            }
            edited={!!draft?.edited}
            loading={showCombined ? !combinedResult : !!selected && !result && ['queued', 'processing'].includes(selected.status)}
            updating={updating}
            onCopy={copy}
            copied={copied}
            onExport={exportOne}
            onExportAll={exportAll}
            doneCount={doneItems.length}
            combined={showCombined}
            pdfAvailable={showCombined ? doneItems.some(isPdfItem) : isPdfItem(selected)}
            pdfCount={doneItems.filter(isPdfItem).length}
            onAddCensorTerm={addCensorTerm}
          />

          {result && (
            <EntitiesPanel entities={result.entities} excluded={excluded} onExclude={exclude} onRestore={restore} />
          )}

          <p className="flex items-start gap-1.5 px-1 text-xs text-slate-600 dark:text-slate-400">
            <Lock className="mt-0.5 h-3.5 w-3.5 shrink-0" aria-hidden />
            {t('privacyNote')}
          </p>
        </section>
      </main>
    </div>
    <ResponsibleUseDialog open={responsibleOpen} dontShowAgain={dontShowResponsible} onClose={closeResponsible} />
    </>
  )
}
