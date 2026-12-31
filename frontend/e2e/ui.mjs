// "Ver original" y navegación con teclado (menú Exportar, filas de documentos, selectores).
import { anonymizeSample, newPage } from './mock.mjs'

export default async function ui({ browser, url, fixture, check, screenshots }) {
  for (const scheme of ['light', 'dark']) {
    const { ctx, page } = await newPage(browser, url, fixture, { scheme, prefs: { responsibleUseDismissed: true } })
    await page.goto(url)
    await anonymizeSample(page)
    const pre = page.locator('pre')
    const toggle = page.locator('[data-testid=toggle-original]')

    if (scheme === 'light') {
      check((await page.getAttribute('[data-testid=option-paste]', 'aria-pressed')) === 'true', 'selector segmentado con aria-pressed')
      const before = await pre.innerText()
      check(before.includes('[PACIENTE_1]') && !before.includes('María José'), 'por defecto se ven los marcadores')
      check((await toggle.getAttribute('aria-pressed')) === 'false', '"Ver original" desactivado por defecto')
      await toggle.focus()
      await page.keyboard.press('Enter')
      check((await toggle.getAttribute('aria-pressed')) === 'true', '"Ver original" se activa con el teclado')
      check((await pre.innerText()).includes('María José González Pérez'), 'muestra el valor original en el texto')
      check(
        (await page.locator('mark[data-placeholder="[PACIENTE_1]"]').getAttribute('title')) === '[PACIENTE_1] · Paciente',
        'el marcador sigue disponible en el título',
      )
      check((await page.getByRole('status').filter({ hasText: 'no compartas esta vista' }).count()) === 1, 'aviso mientras se ven originales')
      await page.click('[data-testid=copy-result]')
      await page.waitForTimeout(150)
      const copied = await page.evaluate(() => window.__calls.filter((c) => c[0] === 'copy_to_clipboard').map((c) => c[1][0]).pop())
      check(Boolean(copied?.includes('[PACIENTE_1]')) && !copied.includes('María'), 'Copiar entrega el texto anonimizado')

      // Revisión de Codex e99d13c: con portapapeles del navegador disponible, la copia pasa igual por la
      // verificación del backend; si la rechaza (o falla), no se escribe nada en el portapapeles.
      await page.evaluate(() => {
        window.__clip = []
        Object.defineProperty(navigator, 'clipboard', {
          value: { writeText: async (t) => { window.__clip.push(t) } }, configurable: true,
        })
        window.__copyResult = { ok: false, error: 'privacy_review_required' }
      })
      const copyCalls = await page.evaluate(() => window.__calls.filter((c) => c[0] === 'copy_to_clipboard').length)
      await page.click('[data-testid=copy-result]')
      await page.waitForTimeout(150)
      check((await page.evaluate(() => window.__clip.length)) === 0, 'copia rechazada por el control: portapapeles intacto')
      check(
        (await page.evaluate(() => window.__calls.filter((c) => c[0] === 'copy_to_clipboard').length)) === copyCalls + 1,
        'la copia siempre consulta al backend',
      )
      check((await page.getByText('alertas de privacidad pendientes').count()) >= 1, 'avisa que hay alertas pendientes')
      // Sin portapapeles nativo (Tauri): el backend aprueba y la interfaz copia ese mismo texto.
      await page.evaluate(() => { window.__copyResult = { ok: true, approved: true, copied: false } })
      await page.click('[data-testid=copy-result]')
      await page.waitForTimeout(150)
      const written = await page.evaluate(() => window.__clip.pop())
      check(Boolean(written?.includes('[PACIENTE_1]')) && !written.includes('María'), 'aprobado: la interfaz copia el texto verificado')
      await page.evaluate(() => {
        delete window.__copyResult
        Object.defineProperty(navigator, 'clipboard', { value: undefined, configurable: true })
      })
      if (screenshots) await page.screenshot({ path: `${screenshots}/ver-original-claro.png` })

      // Semáforo (fase 3): verde informa sin prometer; amarillo, rojo y gris bloquean copiar y exportar
      // sin llamar al backend, y cada decisión es por valor o por página (nunca una confirmación genérica).
      const panel = page.locator('[data-testid=review-panel]')
      check((await panel.getAttribute('data-status')) === 'green', 'semáforo verde sin alertas')
      check((await panel.innerText()).includes('No es una garantía'), 'el verde no se presenta como garantía')
      await page.evaluate(() => {
        window.__review = (d) => {
          const start = Array.from(d.text).join('').indexOf('[PACIENTE_1]')
          const kept = (window.__lastWhitelist || []).includes('[PACIENTE_1]')
          return kept
            ? { status: 'green', alerts: [], pages: { 1: 'green' }, page_counts: { green: 1, yellow: 0, red: 0, gray: 0 }, total_pages: 1, pending_incomplete: [] }
            : { status: 'yellow', alerts: [{ category: 'NAME', rule: 'capitalized_sequence', severity: 'review', start, end: start + 12, page: '1', where: 'text' }],
                pages: { 1: 'yellow' }, page_counts: { green: 0, yellow: 1, red: 0, gray: 0 }, total_pages: 1, pending_incomplete: [] }
        }
      })
      // Un cambio de texto vuelve a verificar: se edita y se restaura.
      await page.click('button[aria-pressed]:has-text("Editar")')
      const area = page.locator('[data-testid=result-text]')
      const original = await area.inputValue()
      await area.fill(original + ' ')
      await page.waitForTimeout(500)
      check((await panel.getAttribute('data-status')) === 'yellow', 'tras editar se vuelve a verificar (amarillo)')
      check((await page.locator('[data-testid=review-alert] mark').innerText()) === '[PACIENTE_1]', 'vista previa del fragmento marcado')
      check((await page.locator('[data-testid=review-dot]').first().getAttribute('data-status')) === 'yellow', 'punto del semáforo en la lista')
      const copiesBefore = await page.evaluate(() => window.__calls.filter((c) => c[0] === 'copy_to_clipboard').length)
      await page.click('[data-testid=copy-result]')
      await page.waitForTimeout(150)
      check(
        (await page.evaluate(() => window.__calls.filter((c) => c[0] === 'copy_to_clipboard').length)) === copiesBefore,
        'amarillo: copiar bloqueado sin llamar al backend',
      )
      check((await page.getByRole('alert').filter({ hasText: 'alertas de privacidad pendientes' }).count()) === 1, 'explica por qué no se copia')
      // «No es un dato personal» conserva sólo ese valor y vuelve a verificar con él.
      await page.evaluate(() => {
        const calls = window.__calls
        const push = calls.push.bind(calls)
        calls.push = (c) => {
          if (c[0] === 'review_documents') window.__lastWhitelist = c[1][1]?.whitelist
          return push(c)
        }
      })
      await page.click('[data-testid=review-keep]')
      await page.waitForTimeout(600)
      const wl = await page.evaluate(() => window.__lastWhitelist)
      check(Array.isArray(wl) && wl.includes('[PACIENTE_1]') && wl.length === 1, 'conservar agrega sólo ese valor')
      check((await panel.getAttribute('data-status')) === 'green', 'resuelta la alerta, vuelve a verde')
      // Gris: páginas sin verificar; aceptar lista esas páginas en ese documento.
      await page.evaluate(() => {
        window.__review = (d) => (d.accept_incomplete || []).includes('2')
          ? { status: 'green', alerts: [], pages: { 1: 'green', 2: 'green' }, page_counts: { green: 2, yellow: 0, red: 0, gray: 0 }, total_pages: 2, pending_incomplete: [] }
          : { status: 'gray', alerts: [], pages: { 1: 'green', 2: 'gray' }, page_counts: { green: 1, yellow: 0, red: 0, gray: 1 }, total_pages: 2, pending_incomplete: ['2'] }
      })
      await area.fill(original)
      await page.waitForTimeout(600)
      check((await panel.getAttribute('data-status')) === 'gray', 'gris con páginas sin verificar')
      check((await page.locator('[data-testid=review-pages]').innerText()).includes('sin verificar 1'), 'cuenta páginas verificadas y pendientes')
      const exportsBefore = await page.evaluate(() => window.__calls.filter((c) => c[0] === 'export_file').length)
      await page.click('[data-testid=copy-result]')
      await page.waitForTimeout(150)
      check((await page.getByRole('alert').filter({ hasText: 'páginas sin verificar' }).count()) === 1, 'gris: bloqueado por defecto')
      await page.click('[data-testid=review-accept-pages]')
      await page.waitForTimeout(600)
      check((await panel.getAttribute('data-status')) === 'green', 'aceptadas esas páginas, verde')
      const lastReview = await page.evaluate(() => window.__calls.filter((c) => c[0] === 'review_documents').pop()[1][0][0])
      check(JSON.stringify(lastReview.accept_incomplete) === '["2"]', 'la aceptación es por página y por documento')
      check((await page.evaluate(() => window.__calls.filter((c) => c[0] === 'export_file').length)) === exportsBefore, 'nada se exportó mientras estaba bloqueado')
      await page.evaluate(() => { delete window.__review })
      await page.click('button[aria-pressed]:has-text("Vista")')

      // Menú Exportar con teclado (patrón ARIA de menú).
      const trigger = page.getByRole('button', { name: 'Exportar' })
      await trigger.focus()
      await page.keyboard.press('ArrowDown')
      check((await page.evaluate(() => document.activeElement.getAttribute('role'))) === 'menuitem', 'Flecha abajo abre el menú en la primera opción')
      await page.keyboard.press('End')
      check(
        await page.evaluate(() => document.activeElement === [...document.querySelectorAll('[role=menu] [role^=menuitem]')].pop()),
        'Fin va a la última opción',
      )
      await page.keyboard.press('Escape')
      check(
        (await page.locator('[role=menu]').count()) === 0 && (await page.evaluate(() => document.activeElement.textContent.includes('Exportar'))),
        'Esc cierra y devuelve el foco al botón',
      )
      await page.keyboard.press('ArrowDown')
      await page.keyboard.press('ArrowDown')
      await page.keyboard.press('Enter')
      await page.waitForTimeout(150)
      const fmt = await page.evaluate(() => window.__calls.filter((c) => c[0] === 'export_file').map((c) => c[1][1]).pop())
      check(fmt === 'txt', `Enter exporta la opción enfocada (${fmt})`)

      // PDF censurado: sólo para documentos que vienen de un PDF (aquí, texto pegado).
      await page.getByRole('button', { name: 'Exportar' }).click()
      check((await page.getByRole('menuitem', { name: /PDF censurado/ }).count()) === 0, 'sin «PDF censurado» para texto pegado')
      await page.keyboard.press('Escape')
      check((await page.getByText('Tipo de PDF').count()) === 1, 'opciones del PDF censurado visibles')
      check((await page.getByText('Calidad de imagen').count()) === 0, 'PDF reconstruido por defecto: sin opciones de imagen')
      await page.getByRole('button', { name: 'Diseño original' }).click()
      check((await page.getByText('Calidad de imagen').count()) === 1, 'diseño original: muestra la calidad de imagen')
      check((await page.getByText(/conserva imágenes del documento/).count()) === 1, 'diseño original: advierte')
      await page.getByRole('button', { name: 'Reconstruido (recomendado)' }).click()

      // Palabras a censurar: se envían al backend, no se guardan y avisan si no aparecen.
      await page.fill('[data-testid=censor-terms]', 'Clínica Los Andes\nNeumonía')
      await page.click('[data-testid=censor-apply]')
      await page.waitForTimeout(800) // re-anonimización con las nuevas opciones
      const sent = await page.evaluate(() => window.__calls.filter((c) => c[0] === 'reprocess').map((c) => c[1][0]).pop())
      check(JSON.stringify(sent?.custom_terms) === JSON.stringify(['Clínica Los Andes', 'Neumonía']), 'las palabras se envían al backend')
      check((await page.getByTestId('censor-stats').innerText()).includes('Sin coincidencias'), 'avisa las palabras sin coincidencias')
      await page.getByText('Sólo estas palabras').click()
      await page.waitForTimeout(800)
      check((await page.getByText('Detección automática desactivada').count()) >= 1, 'aviso visible con «Sólo estas palabras»')
      const stored = await page.evaluate(() => localStorage.getItem('__mock_prefs_json') || '{}')
      check(!stored.includes('Clínica') && !stored.includes('only_custom'), 'ni las palabras ni el modo se guardan')
      await page.getByText('Sólo estas palabras').click()

      // Clic derecho sobre texto seleccionado: añadir a palabras a censurar y deshacer con Ctrl+Z (10 s).
      const selectInResult = (word) => page.evaluate((w) => {
        const pre = document.querySelector('[data-testid=result-text]')
        const walker = document.createTreeWalker(pre, NodeFilter.SHOW_TEXT)
        let node
        while ((node = walker.nextNode())) {
          const i = node.textContent.indexOf(w)
          if (i >= 0) {
            const range = document.createRange()
            range.setStart(node, i)
            range.setEnd(node, i + w.length)
            const sel = window.getSelection()
            sel.removeAllRanges()
            sel.addRange(range)
            const r = range.getBoundingClientRect()
            return { x: r.left + r.width / 2, y: r.top + r.height / 2 }
          }
        }
        return null
      }, word)
      const lastTerms = () => page.evaluate(() => window.__calls.filter((c) => c[0] === 'reprocess').map((c) => c[1][0].custom_terms).pop())
      let at = await selectInResult('Pedro Salinas')
      check(Boolean(at), 'texto seleccionable en el resultado')
      await page.mouse.click(at.x, at.y, { button: 'right' })
      const addItem = page.getByRole('menuitem', { name: /Añadir «Pedro Salinas» a palabras a censurar/ })
      check((await addItem.count()) === 1, 'clic derecho ofrece añadir la selección')
      if (screenshots) await page.screenshot({ path: `${screenshots}/censurar-seleccion.png` })
      await addItem.click()
      await page.waitForTimeout(600)
      check((await lastTerms())?.includes('Pedro Salinas'), 'la selección se envía como palabra a censurar')
      check((await page.inputValue('[data-testid=censor-terms]')).includes('Pedro Salinas'), 'aparece en la caja de palabras a censurar')
      check((await page.getByTestId('censor-undo').innerText()).includes('Ctrl+Z'), 'aviso con Ctrl+Z para deshacer')
      if (screenshots) await page.screenshot({ path: `${screenshots}/censurar-deshacer.png` })
      await page.keyboard.press('Control+z')
      await page.waitForTimeout(600)
      check(!(await lastTerms())?.includes('Pedro Salinas'), 'Ctrl+Z quita lo añadido')
      check(!(await page.inputValue('[data-testid=censor-terms]')).includes('Pedro Salinas'), 'Ctrl+Z también lo quita de la caja')
      check((await page.getByTestId('censor-undo').count()) === 0, 'el aviso de deshacer desaparece')
      at = await selectInResult('Pedro Salinas')
      await page.mouse.click(at.x, at.y, { button: 'right' })
      await page.keyboard.press('Escape')
      check((await page.getByTestId('selection-menu').count()) === 0, 'Esc cierra el menú sin añadir')
      at = await selectInResult('Pedro Salinas')
      await page.mouse.click(at.x, at.y, { button: 'right' })
      await page.keyboard.press('Enter')
      await page.waitForTimeout(10_600)
      check((await page.getByTestId('censor-undo').count()) === 0, 'tras 10 s ya no se ofrece deshacer')
      await page.keyboard.press('Control+z')
      await page.waitForTimeout(600)
      check((await lastTerms())?.includes('Pedro Salinas'), 'Ctrl+Z después de 10 s no quita nada')
      await page.click('[data-testid=result-text]', { button: 'right', position: { x: 5, y: 5 } })
      check((await page.getByTestId('selection-menu').count()) === 0, 'sin selección queda el menú normal')
      const storedTerms = await page.evaluate(() => localStorage.getItem('__mock_prefs_json') || '{}')
      check(!storedTerms.includes('Salinas'), 'lo añadido no se guarda al cerrar')

      // Ahorro de recursos: preferencia guardada (la lee el backend) y 1 proceso fijo.
      await page.getByText('Ahorro de recursos').click()
      await page.waitForTimeout(150)
      const lowPref = await page.evaluate(() => window.__calls.filter((c) => c[0] === 'set_pref' && c[1][0] === 'lowResources').pop())
      check(lowPref?.[1][1] === true, '«Ahorro de recursos» se guarda como preferencia')
      check(await page.locator('#low-resources').isChecked(), 'interruptor activado')
      await page.getByText('Ahorro de recursos').click()
      await page.waitForTimeout(150)
      check(!(await page.locator('#low-resources').isChecked()), 'se puede desactivar')

      const row = page.locator('li:has(button[aria-current])')
      check((await row.locator('button').count()) === 2 && (await row.locator('[role=button]').count()) === 0, 'fila de documento sin controles anidados')
      check((await row.locator('button').nth(1).getAttribute('aria-label')).startsWith('Quitar'), 'botón quitar nombra el documento')

      // Todo junto: opción aparte (desactivada por defecto) para ver, copiar y exportar todo en uno.
      check((await page.getByTestId('combine-toggle').count()) === 0, 'sin «Ver todo junto» con un solo documento')
      await page.fill('[data-testid=paste-text]', 'Paciente: Pedro Soto Rojas')
      await page.click('[data-testid=anonymize-text]')
      await page.waitForTimeout(150)
      const combineBox = page.locator('#combine-all')
      check((await combineBox.count()) === 1 && !(await combineBox.isChecked()), '«Ver todo junto» aparece desactivado con 2 documentos')
      // Aceptar una página sin verificar en «todo junto» la liga a ese documento (no a su posición).
      await page.evaluate(() => {
        window.__review = (d) => d.id !== 'combined' || (d.accept_incomplete || []).includes(`${d.ids[1]}#1`)
          ? { status: 'green', alerts: [], pages: { '1:1': 'green', '2:1': 'green' }, page_counts: { green: 2, yellow: 0, red: 0, gray: 0 }, total_pages: 2, pending_incomplete: [] }
          : { status: 'gray', alerts: [], pages: { '1:1': 'green', '2:1': 'gray' }, page_counts: { green: 1, yellow: 0, red: 0, gray: 1 }, total_pages: 2, pending_incomplete: ['2:1'] }
      })
      await page.getByText('Ver todo junto').click()
      await page.waitForTimeout(500)
      const combineCall = await page.evaluate(() => window.__calls.filter((c) => c[0] === 'combine_items').pop())
      check(combineCall?.[1][0].length === 2, 'se agrupan los 2 documentos')
      check((await pre.innerText()).includes('Documento 2 de 2'), 'la ventana derecha muestra todo junto')
      check((await page.getByText('Todo junto · 2 documentos').count()) === 1, 'título de la vista agrupada')
      check((await page.locator('li button[aria-current]').count()) === 0, 'ningún archivo marcado como seleccionado')
      const combinedPanel = page.locator('[data-testid=review-panel]')
      await page.waitForFunction(() => document.querySelector('[data-testid=review-panel]')?.dataset.status === 'gray', null, { timeout: 3000 }).catch(() => {})
      check((await combinedPanel.getAttribute('data-status')) === 'gray', 'todo junto: gris con una página sin verificar')
      await page.click('[data-testid=review-accept-pages]')
      await page.waitForTimeout(600)
      const combinedReview = await page.evaluate(() => window.__calls.filter((c) => c[0] === 'review_documents').pop()[1][0].find((d) => d.id === 'combined'))
      check(combinedReview?.accept_incomplete?.length === 1 && combinedReview.accept_incomplete[0] === `${combinedReview.ids[1]}#1`,
        'todo junto: la aceptación queda ligada al documento («<id>#página»), no a «2:1»')
      check((await combinedPanel.getAttribute('data-status')) === 'green', 'todo junto: aceptada esa página, verde')
      await page.evaluate(() => { delete window.__review })
      await page.click('[data-testid=copy-result]')
      await page.waitForTimeout(150)
      const copiedAll = await page.evaluate(() => window.__calls.filter((c) => c[0] === 'copy_to_clipboard').map((c) => c[1][0]).pop())
      check(Boolean(copiedAll?.includes('Documento 1 de 2') && copiedAll.includes('Documento 2 de 2')), 'Copiar copia todo junto')
      await page.getByRole('button', { name: 'Exportar' }).click()
      check((await page.getByText('Todo junto (2 documentos)').count()) === 1, 'Exportar ofrece el archivo agrupado')
      check((await page.getByText(/Todos los documentos/).count()) === 0, 'sin exportación por separado en la vista agrupada')
      await page.getByRole('menuitem', { name: 'Markdown (.md)' }).click()
      await page.waitForTimeout(150)
      const exported = await page.evaluate(() => window.__calls.filter((c) => c[0] === 'export_file').map((c) => c[1][0]).pop())
      check(exported?.id === 'combined' && exported.ids?.length === 2, 'Exportar envía todos los documentos juntos')
      if (screenshots) await page.screenshot({ path: `${screenshots}/todo-junto.png` })
      const storedAll = await page.evaluate(() => localStorage.getItem('__mock_prefs_json') || '{}')
      check(!storedAll.includes('combine'), 'la opción no se guarda (no es permanente)')
      await page.locator('li button').first().click()
      check(!(await combineBox.isChecked()) && (await page.locator('li button[aria-current]').count()) === 1, 'elegir un archivo vuelve a la vista individual')

      // Lote: con un documento que no está en verde no se exporta ninguno (nunca se omite en silencio).
      await page.evaluate(() => {
        window.__review = (d) => /-\d+$/.test(d.id)
          ? { status: 'yellow', alerts: [], pages: { 1: 'yellow' }, page_counts: { green: 0, yellow: 1, red: 0, gray: 0 }, total_pages: 1, pending_incomplete: [] }
          : { status: 'green', alerts: [], pages: { 1: 'green' }, page_counts: { green: 1, yellow: 0, red: 0, gray: 0 }, total_pages: 1, pending_incomplete: [] }
      })
      await page.click('button[aria-pressed]:has-text("Editar")')
      const area2 = page.locator('[data-testid=result-text]')
      await area2.fill((await area2.inputValue()) + ' ')
      await page.waitForTimeout(600)
      check((await page.locator('[data-testid=batch-review]').innerText()).includes('1 por revisar'), 'resumen del lote por estado')
      await page.getByRole('button', { name: 'Exportar' }).click()
      await page.getByRole('menuitem', { name: 'Markdown (.md)' }).last().click()
      await page.waitForTimeout(150)
      check((await page.evaluate(() => window.__calls.filter((c) => c[0] === 'export_batch').length)) === 0, 'lote con un documento en amarillo: no se exporta ninguno')
      check((await page.getByRole('alert').filter({ hasText: 'no está en verde' }).count()) === 1, 'avisa cuántos documentos bloquean el lote')
      await page.evaluate(() => { delete window.__review })
      await page.click('button[aria-pressed]:has-text("Vista")')
    } else {
      await toggle.click()
      if (screenshots) await page.screenshot({ path: `${screenshots}/ver-original-oscuro.png` })
      check((await toggle.getAttribute('aria-pressed')) === 'true', '"Ver original" también en tema oscuro')
    }
    await ctx.close()
  }
}
