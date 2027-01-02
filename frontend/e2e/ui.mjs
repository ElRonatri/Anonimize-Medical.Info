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
      await page.getByText('Ver todo junto').click()
      await page.waitForTimeout(500)
      const combineCall = await page.evaluate(() => window.__calls.filter((c) => c[0] === 'combine_items').pop())
      check(combineCall?.[1][0].length === 2, 'se agrupan los 2 documentos')
      check((await pre.innerText()).includes('Documento 2 de 2'), 'la ventana derecha muestra todo junto')
      check((await page.getByText('Todo junto · 2 documentos').count()) === 1, 'título de la vista agrupada')
      check((await page.locator('li button[aria-current]').count()) === 0, 'ningún archivo marcado como seleccionado')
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
    } else {
      await toggle.click()
      if (screenshots) await page.screenshot({ path: `${screenshots}/ver-original-oscuro.png` })
      check((await toggle.getAttribute('aria-pressed')) === 'true', '"Ver original" también en tema oscuro')
    }
    await ctx.close()
  }
}
