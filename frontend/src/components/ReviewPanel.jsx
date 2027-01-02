import { CircleAlert, CircleCheck, CircleDashed, EyeOff, Loader2, ShieldAlert, ShieldCheck } from 'lucide-react'
import { useI18n } from '../i18n.jsx'
import { Button, cx } from './ui.jsx'

// Semáforo de revisión: lo calcula el backend con el mismo verificador independiente que bloquea
// la exportación. Verde nunca es una garantía; amarillo, rojo y gris bloquean copiar y exportar.
export const LIGHT_STYLES = {
  green: 'border-teal-200 bg-teal-50 text-teal-900 dark:border-teal-500/30 dark:bg-teal-500/10 dark:text-teal-100',
  yellow: 'border-amber-300 bg-amber-50 text-amber-950 dark:border-amber-500/40 dark:bg-amber-500/10 dark:text-amber-100',
  red: 'border-rose-300 bg-rose-50 text-rose-900 dark:border-rose-500/40 dark:bg-rose-500/10 dark:text-rose-100',
  gray: 'border-slate-300 bg-slate-100 text-slate-800 dark:border-slate-600 dark:bg-slate-800 dark:text-slate-100',
  checking: 'border-slate-200 bg-white text-slate-700 dark:border-slate-700 dark:bg-slate-900 dark:text-slate-200',
}
export const DOT_STYLES = {
  green: 'bg-teal-600 dark:bg-teal-400',
  yellow: 'bg-amber-500',
  red: 'bg-rose-600',
  gray: 'bg-slate-400 dark:bg-slate-500',
  checking: 'bg-slate-300 dark:bg-slate-600',
}
const ICONS = { green: ShieldCheck, yellow: CircleAlert, red: ShieldAlert, gray: CircleDashed, checking: Loader2 }

// Las posiciones del backend cuentan caracteres (puntos de código), no unidades UTF-16.
export function codePointSlice(text, start, end) {
  return Array.from(text || '').slice(start, end).join('')
}

function Preview({ text, alert }) {
  const chars = Array.from(text || '')
  const before = chars.slice(Math.max(0, alert.start - 40), alert.start).join('').replace(/\s+/g, ' ')
  const flagged = chars.slice(alert.start, alert.end).join('')
  const after = chars.slice(alert.end, alert.end + 40).join('').replace(/\s+/g, ' ')
  return (
    <span className="block break-words font-mono text-xs text-slate-700 dark:text-slate-300">
      …{before}
      <mark className="rounded bg-amber-200 px-0.5 text-slate-950 dark:bg-amber-400/40 dark:text-amber-50">{flagged}</mark>
      {after}…
    </span>
  )
}

export default function ReviewPanel({ review, checking, text, onHide, onKeep, onAcceptPages }) {
  const { t } = useI18n()
  if (!review && !checking) return null
  const status = checking || !review ? 'checking' : review.status
  const Icon = ICONS[status]
  const alerts = review?.alerts || []
  const pending = review?.pending_incomplete || []
  const counts = review?.page_counts || {}
  const critical = alerts.filter((a) => a.severity === 'critical').length
  const headline = {
    green: t('review.green'),
    yellow: t('review.yellow', alerts.length),
    red: t('review.red', critical),
    gray: t('review.gray', pending.length),
    checking: t('review.checking'),
  }[status]
  const detail = {
    green: t('review.greenDetail'),
    yellow: t('review.yellowDetail'),
    red: t('review.redDetail'),
    gray: t('review.grayDetail'),
    checking: t('review.checkingDetail'),
  }[status]
  const pageLabel = (p) => (p.includes(':') ? t('review.docPage', ...p.split(':')) : t('review.page', p))

  return (
    <section
      aria-label={t('review.title')}
      data-testid="review-panel"
      data-status={status}
      className={cx('rounded-xl border px-3 py-2 text-sm', LIGHT_STYLES[status])}
    >
      <div className="flex items-start gap-2" role="status">
        <Icon className={cx('mt-0.5 h-4 w-4 shrink-0', status === 'checking' && 'animate-spin')} aria-hidden />
        <div className="min-w-0 flex-1">
          <p className="font-semibold" data-testid="review-headline">{headline}</p>
          <p className="text-xs opacity-90">{detail}</p>
          {review && !checking && (
            <p className="mt-1 text-xs" data-testid="review-pages">
              {t('review.pageSummary', review.total_pages, counts.green ?? 0, counts.yellow ?? 0, counts.red ?? 0, counts.gray ?? 0)}
            </p>
          )}
        </div>
      </div>

      {!checking && alerts.length > 0 && (
        <ul className="mt-2 max-h-60 space-y-1.5 overflow-y-auto" data-testid="review-alerts">
          {alerts.map((a, i) => {
            const value = codePointSlice(text, a.start, a.end).trim()
            return (
              <li key={`${a.start}-${a.end}-${a.rule}`} className="rounded-lg bg-white/70 p-2 dark:bg-slate-950/40" data-testid="review-alert">
                <div className="flex flex-wrap items-center gap-x-2 text-xs font-medium">
                  <span className={cx('h-2 w-2 rounded-full', a.severity === 'critical' ? DOT_STYLES.red : DOT_STYLES.yellow)} aria-hidden />
                  <span>{a.severity === 'critical' ? t('review.critical') : t('review.ambiguous')}</span>
                  <span>· {t(`review.categories.${a.category}`)}</span>
                  {a.page && <span>· {pageLabel(a.page)}</span>}
                  <span className="sr-only">{t('review.alertNumber', i + 1)}</span>
                </div>
                <Preview text={text} alert={a} />
                {value && (
                  <div className="mt-1.5 flex flex-wrap gap-1.5">
                    <Button variant="primary" className="px-2 py-1 text-xs" onClick={() => onHide(value)} data-testid="review-hide">
                      <EyeOff className="h-3.5 w-3.5" aria-hidden /> {t('review.hide')}
                    </Button>
                    <Button className="px-2 py-1 text-xs" onClick={() => onKeep(value)} data-testid="review-keep">
                      {t('review.keep')}
                    </Button>
                  </div>
                )}
              </li>
            )
          })}
        </ul>
      )}

      {!checking && pending.length > 0 && (
        <div className="mt-2 rounded-lg bg-white/70 p-2 text-xs dark:bg-slate-950/40" data-testid="review-incomplete">
          <p>{t('review.incompletePages', pending.map(pageLabel).join(', '))}</p>
          <Button className="mt-1.5 px-2 py-1 text-xs" onClick={() => onAcceptPages(pending)} data-testid="review-accept-pages">
            <CircleCheck className="h-3.5 w-3.5" aria-hidden /> {t('review.acceptPages', pending.length)}
          </Button>
        </div>
      )}
    </section>
  )
}
