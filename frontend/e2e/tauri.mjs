// La interfaz funciona igual con el backend Rust (Tauri): todas las llamadas pasan por invoke('api').
import { anonymizeSample, newPage } from './mock.mjs'

export default async function tauri({ browser, url, fixture, check }) {
  const { ctx, page } = await newPage(browser, url, fixture, { tauri: true, prefs: { responsibleUseDismissed: true } })
  await page.goto(url)
  await anonymizeSample(page)
  const text = await page.locator('pre').innerText()
  check(text.includes('[PACIENTE_1]'), 'Tauri: el texto se anonimiza a través de invoke')
  const calls = await page.evaluate(() => window.__calls.filter((c) => c[0] === '__tauri__').map((c) => c[1]))
  check(calls.includes('get_app_info') && calls.includes('process_text') && calls.includes('get_prefs'), 'Tauri: info, preferencias y proceso usan el comando api')
  check((await page.evaluate(() => typeof window.pywebview)) === 'undefined', 'Tauri: sin PyWebView')
  check(page.external.length === 0, 'Tauri: sin peticiones externas')
  await ctx.close()
}
