// The Logs app. The test server answers from the sample lines
// (--sample-services), so the numbers are the same on every machine.
import { expect, test } from '@playwright/test'
import type { Page, WebSocket } from '@playwright/test'
import { openDesktop, railButton, windowOf } from './helpers'

test.beforeEach(async ({ page }) => {
  await openDesktop(page)
})

const sidebar = (page: Page) => windowOf(page, 'Logs').getByRole('navigation', { name: 'Sources' })

/** Records the WebSockets of the logs route, and which of them are open. */
function watchStreams(page: Page) {
  const all: WebSocket[] = []
  const open = new Set<WebSocket>()
  page.on('websocket', (socket) => {
    if (!socket.url().includes('/api/v1/logs')) return
    all.push(socket)
    open.add(socket)
    socket.on('close', () => open.delete(socket))
  })
  return { all, open }
}

test('Logs opens on the overview and reads no lines until a source is opened', async ({ page }) => {
  const streams = watchStreams(page)
  await railButton(page, 'Logs').click()
  const win = windowOf(page, 'Logs')
  await expect(win.getByRole('heading', { name: 'What went wrong' })).toBeVisible()

  // The counts of the sample lines, errors first.
  await expect(win.getByText('errors in 2 sources')).toBeVisible()
  const sources = win.getByRole('table').getByRole('row')
  await expect(sources.nth(1)).toContainText('nginx.service')
  await expect(sources.nth(1)).toContainText('3 times')
  await expect(sidebar(page).getByRole('button', { name: /nginx/ })).toContainText('4 errors')
  await expect(sidebar(page).getByRole('button', { name: /Sign-ins/ })).toContainText('4 warnings')
  expect(streams.all).toHaveLength(0)

  // A source opens 1 stream. It ends by itself: Follow is off.
  await sidebar(page).getByRole('button', { name: /nginx/ }).click()
  await expect(win).toHaveAttribute('aria-label', 'Logs - nginx')
  await expect(win.getByRole('row').filter({ hasText: 'wp-login' })).toBeVisible()
  expect(streams.all).toHaveLength(1)
  await expect.poll(() => streams.open.size).toBe(0)

  // With Follow on, the stream stays open until the window closes.
  await win.getByRole('button', { name: 'Follow', exact: true }).click()
  await expect(win.getByRole('button', { name: 'Following' })).toHaveAttribute('aria-pressed', 'true')
  await expect.poll(() => streams.open.size).toBe(1)
  expect(streams.all).toHaveLength(2)
  await win.getByRole('button', { name: 'Close', exact: true }).first().click()
  await expect.poll(() => streams.open.size).toBe(0)
  expect(streams.all).toHaveLength(2)
})

test('equal lines are 1 row, and the level and the search narrow the list', async ({ page }) => {
  await railButton(page, 'Logs').click()
  const win = windowOf(page, 'Logs')
  await sidebar(page).getByRole('button', { name: /nginx/ }).click()
  const rows = win.getByRole('table').locator('.logs-row')
  // 3 lines that differ in the address of the client, and 1 other line.
  await expect(rows).toHaveCount(2)
  await expect(win.getByText('4 lines shown as 2 rows.')).toBeVisible()
  const folded = win.getByRole('button', { name: /^3 times, .* - show each$/ })
  await folded.click()
  await expect(rows).toHaveCount(5)
  await expect(rows.filter({ hasText: '203.0.113.80' })).toHaveCount(1)
  await win.getByRole('button', { name: /show as 1 row$/ }).click()
  await expect(rows).toHaveCount(2)

  // A row opens the details pane. Escape closes it.
  await rows.filter({ hasText: 'wp-login' }).click()
  const details = win.getByRole('complementary', { name: 'Details of the selected line' })
  await expect(details).toContainText('wp-login.php')
  await rows.filter({ hasText: 'wp-login' }).press('Escape')
  await expect(details).toHaveCount(0)

  await win.getByRole('group', { name: 'Level' }).getByRole('button', { name: 'All levels' }).click()
  await expect(rows.filter({ hasText: 'Started A high performance web server' })).toHaveCount(1)
  await win.getByRole('searchbox').fill('wp-login')
  await expect(rows).toHaveCount(1)

  // A source with no error and no warning says so. The level stays when
  // the source changes.
  await sidebar(page).getByRole('button', { name: 'postgresql' }).click()
  await expect(rows.filter({ hasText: 'checkpoint complete' })).toHaveCount(1)
  await win.getByRole('group', { name: 'Level' }).getByRole('button', { name: 'Warnings and up' }).click()
  await expect(win.getByText('postgresql logged no error and no warning in the last 24 hours.')).toBeVisible()
  await win.getByRole('button', { name: 'Show all levels' }).click()
  await expect(rows.filter({ hasText: 'checkpoint complete' })).toHaveCount(1)
})

test('a message with HTML in it is shown as text', async ({ page }) => {
  let dialogs = 0
  page.on('dialog', (dialog) => {
    dialogs += 1
    void dialog.dismiss()
  })
  await railButton(page, 'Logs').click()
  const win = windowOf(page, 'Logs')
  const html = '<img src=x onerror=alert(1)><b>bold</b>'
  // In the overview, in the list and in the details pane.
  await expect(win.getByRole('table').getByText(html)).toBeVisible()
  await sidebar(page).getByRole('button', { name: /^app/ }).click()
  const row = win.getByRole('table').locator('.logs-row').filter({ hasText: html })
  await row.click()
  await expect(win.getByRole('complementary').getByText(html)).toBeVisible()
  await expect(win.locator('img, b')).toHaveCount(0)
  expect(dialogs).toBe(0)
})

test('a service opens its logs, and Logs opens the service', async ({ page }) => {
  await railButton(page, 'Services').click()
  const services = windowOf(page, 'Services')
  await services.locator('tr.svc-row').filter({ hasText: 'backup.service' }).click()
  await services.getByRole('button', { name: 'View logs' }).click()

  const logs = windowOf(page, 'Logs')
  await expect(logs).toHaveAttribute('aria-label', 'Logs - backup')
  await expect(logs.getByRole('heading', { name: 'backup.service' })).toBeVisible()
  await expect(logs.locator('.logs-row').filter({ hasText: 'No space left on device' })).toHaveCount(1)

  await sidebar(page).getByRole('button', { name: /nginx/ }).click()
  await logs.getByRole('button', { name: 'Open in Services' }).click()
  await expect(services.getByRole('complementary', { name: 'Details of nginx.service' })).toBeVisible()
})

test('the search opens the logs of a service', async ({ page }) => {
  await page.keyboard.press('Control+k')
  await page.getByRole('combobox').fill('postgres')
  await page.getByRole('option', { name: /Logs of postgresql/ }).click()
  await expect(windowOf(page, 'Logs').getByRole('heading', { name: 'postgresql.service' })).toBeVisible()
})
