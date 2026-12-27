// The Services app. The test server shows the sample units (--sample-services),
// so the list is the same on every machine.
import { expect, test } from '@playwright/test'
import { openDesktop, railButton, windowOf } from './helpers'

test.beforeEach(async ({ page }) => {
  await openDesktop(page)
})

test('Services lists the failed unit first, filters, and shows the details of a unit', async ({ page }) => {
  await railButton(page, 'Services').click()
  const win = windowOf(page, 'Services')
  const rows = win.getByRole('table').locator('tbody tr.svc-row')
  await expect(rows.first()).toContainText('backup.service')
  await expect(rows.first()).toContainText('Failed')

  // Parts of the system are in a folded group below.
  await expect(rows.filter({ hasText: 'systemd-journald.service' })).toHaveCount(0)
  await win.getByRole('button', { name: /^System services/ }).click()
  await expect(rows.filter({ hasText: 'systemd-journald.service' })).toHaveCount(1)

  await win.getByRole('searchbox').fill('web server')
  await expect(rows).toHaveCount(1)
  await rows.getByRole('button', { name: 'nginx.service' }).click()
  const details = win.getByRole('complementary', { name: 'Details of nginx.service' })
  await expect(details).toContainText('812')
  await expect(details).toContainText('/etc/systemd/system/nginx.service')
  await expect(win).toHaveAttribute('aria-label', 'Services - nginx.service')
  // The test server has no root program: the actions are shown and disabled.
  await expect(details.getByRole('button', { name: 'Restart' })).toBeDisabled()
  await expect(details).toContainText('does not run rackdesk-root')

  await details.getByRole('button', { name: 'Close details' }).click()
  await expect(details).toHaveCount(0)

  // A click on any cell of the row opens the details, not only on the name.
  await rows.first().locator('td').last().click()
  await expect(details).toBeVisible()
})

test('the search finds a service and opens it in Services', async ({ page }) => {
  await page.keyboard.press('Control+k')
  await page.getByRole('combobox').fill('postgres')
  await page.getByRole('option', { name: /postgresql\.service/ }).click()
  const win = windowOf(page, 'Services')
  await expect(win.getByRole('complementary', { name: 'Details of postgresql.service' })).toContainText('934')
})
