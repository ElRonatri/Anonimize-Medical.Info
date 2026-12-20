import { useEffect, useRef } from 'react'
import { EyeOff } from 'lucide-react'
import { useI18n } from '../i18n.jsx'

export const MAX_TERM_LENGTH = 120
const PLACEHOLDER_RE = /\[[A-Z][A-Z_]*\d*\]/g

// Texto seleccionado -> palabra a censurar: sin marcadores ([PACIENTE_1]) ni signos de Markdown,
// con espacios normalizados y sin puntuación en los extremos.
export function selectionToTerm(raw) {
  return String(raw || '')
    .replace(PLACEHOLDER_RE, ' ')
    .replace(/[*_`#>|]+/g, ' ')
    .replace(/\s+/g, ' ')
    .trim()
    .replace(/^[\s.,;:()"'«»“”-]+|[\s.,;:()"'«»“”-]+$/g, '')
}

// Menú contextual (clic derecho sobre texto seleccionado en el resultado).
export default function SelectionMenu({ menu, onAdd, onClose }) {
  const { t } = useI18n()
  const ref = useRef(null)

  useEffect(() => {
    if (!menu) return undefined
    ref.current?.querySelector('[role=menuitem]')?.focus()
    const close = (e) => {
      if (!ref.current?.contains(e.target)) onClose()
    }
    const key = (e) => {
      if (e.key === 'Escape' || e.key === 'Tab') {
        e.preventDefault()
        onClose()
      }
    }
    document.addEventListener('mousedown', close)
    document.addEventListener('keydown', key)
    window.addEventListener('resize', onClose)
    document.addEventListener('scroll', onClose, true)
    return () => {
      document.removeEventListener('mousedown', close)
      document.removeEventListener('keydown', key)
      window.removeEventListener('resize', onClose)
      document.removeEventListener('scroll', onClose, true)
    }
  }, [menu, onClose])

  if (!menu) return null
  const tooLong = menu.term.length > MAX_TERM_LENGTH
  const shown = menu.term.length > 40 ? `${menu.term.slice(0, 40)}…` : menu.term
  const x = Math.min(menu.x, window.innerWidth - 300)
  const y = Math.min(menu.y, window.innerHeight - 60)

  return (
    <div
      ref={ref}
      role="menu"
      aria-label={t('censorTitle')}
      data-testid="selection-menu"
      style={{ left: Math.max(4, x), top: Math.max(4, y) }}
      className="fixed z-40 w-72 rounded-xl border border-slate-200 bg-white p-1.5 shadow-lg dark:border-slate-700 dark:bg-slate-900"
    >
      <button
        type="button"
        role="menuitem"
        disabled={tooLong}
        onClick={() => onAdd(menu.term)}
        className="flex w-full items-start gap-2 rounded-md px-2.5 py-1.5 text-left text-sm text-slate-700 outline-none hover:bg-slate-100 focus-visible:bg-slate-100 focus-visible:ring-2 focus-visible:ring-teal-600 disabled:cursor-not-allowed disabled:opacity-60 dark:text-slate-200 dark:hover:bg-slate-800 dark:focus-visible:bg-slate-800"
      >
        <EyeOff className="mt-0.5 h-4 w-4 shrink-0 text-slate-500 dark:text-slate-400" aria-hidden />
        <span className="min-w-0 break-words">
          {tooLong ? t('censorAddTooLong', MAX_TERM_LENGTH) : t('censorAddMenu', shown)}
        </span>
      </button>
    </div>
  )
}
