import { expect, test } from '@playwright/test'
import { PASSWORD, expectAccessible, openDesktop, railButton, resetPassword, restoreAccount, taskbar, totp, windowOf } from './helpers'

test('a wrong password shows an error and the right one opens the desktop', async ({ page }) => {
  await page.goto('/')
  await expect(page.getByRole('heading', { name: 'Sign in' })).toBeVisible()

  await page.getByLabel('Password', { exact: true }).fill('not the password')
  await page.getByRole('button', { name: 'Sign in' }).click()
  await expect(page.getByRole('alert')).toHaveText('Wrong username or password.')

  await page.getByLabel('Password', { exact: true }).fill(PASSWORD)
  await page.getByRole('button', { name: 'Sign in' }).click()
  await expect(taskbar(page)).toBeVisible()
})

test('a generated password must be replaced before the desktop opens', async ({ page }) => {
  const generated = resetPassword()
  await page.goto('/')
  await page.getByLabel('Password', { exact: true }).fill(generated)
  await page.getByRole('button', { name: 'Sign in' }).click()

  await expect(page.getByRole('heading', { name: 'Set a new password' })).toBeVisible()
  const save = page.getByRole('button', { name: 'Save and continue' })
  await expect(save).toBeDisabled()

  await page.getByLabel('New password').fill(PASSWORD)
  await page.getByLabel('Confirm password').fill('something else')
  await expect(save).toBeDisabled()
  await page.getByLabel('Confirm password').fill(PASSWORD)
  await save.click()

  await expect(taskbar(page)).toBeVisible()
  await expect(page.getByRole('status').filter({ hasText: 'Password set.' })).toBeVisible()
})

test('after a reload the first-password page asks for the printed password', async ({ page }) => {
  const generated = resetPassword()
  await page.goto('/')
  await page.getByLabel('Password', { exact: true }).fill(generated)
  await page.getByRole('button', { name: 'Sign in' }).click()
  await expect(page.getByRole('heading', { name: 'Set a new password' })).toBeVisible()
  await expect(page.getByLabel('Printed password')).toHaveCount(0)

  await page.reload()
  await page.getByLabel('Printed password').fill(generated)
  await page.getByLabel('New password').fill(PASSWORD)
  await page.getByLabel('Confirm password').fill(PASSWORD)
  await page.getByRole('button', { name: 'Save and continue' }).click()
  await expect(taskbar(page)).toBeVisible()
})

for (const scheme of ['light', 'dark'] as const) {
  test(`the sign-in page passes the accessibility checks in the ${scheme} theme`, async ({ page }) => {
    await page.emulateMedia({ colorScheme: scheme })
    await page.goto('/')
    await expect(page.getByRole('heading', { name: 'Sign in' })).toBeVisible()
    await expect(page.locator('html')).toHaveAttribute('data-theme', scheme)
    await expectAccessible(page)

    await page.getByLabel('Password', { exact: true }).fill('not the password')
    await page.getByRole('button', { name: 'Sign in' }).click()
    await expect(page.getByRole('alert')).toBeVisible()
    await expectAccessible(page)
  })
}

test.describe('two-step sign-in', () => {
  // A failed test must not leave the second step on for the other files.
  test.afterAll(restoreAccount)

  // The sign-in in the UI takes 2 requests: the password, then the password
  // with the code. That can break while every test of the server passes.
  test('it is turned on in Settings, asked for at sign-in, and turned off again', async ({ page }) => {
    await openDesktop(page)
    await railButton(page, 'Settings').click()
    const settings = windowOf(page, 'Settings')
    const block = settings.locator('.settings-two-step')
    await expect(block).toContainText('Off.')
    await block.getByRole('button', { name: 'Turn on' }).click()

    const dialog = page.getByRole('dialog', { name: 'Turn on two-step sign-in' })
    await dialog.getByLabel('Current password').fill(PASSWORD)
    await dialog.getByRole('button', { name: 'Continue' }).click()
    await expect(dialog.getByRole('img', { name: /QR code/ })).toBeVisible()
    const secret = ((await dialog.locator('.two-step-secret code').textContent()) ?? '').replaceAll(' ', '')
    expect(secret).toMatch(/^[A-Z2-7]{32}$/)
    await expectAccessible(page)

    await dialog.getByLabel('Code from the app').fill(totp(secret))
    await dialog.getByRole('button', { name: 'Turn on' }).click()
    const codes = dialog.getByRole('list', { name: 'Recovery codes' }).getByRole('listitem')
    await expect(codes).toHaveCount(10)
    const recovery = (await codes.first().textContent()) ?? ''
    // The codes are shown once, so Escape does not close this screen.
    await page.keyboard.press('Escape')
    await expect(codes).toHaveCount(10)
    await expectAccessible(page)
    await dialog.getByRole('button', { name: 'I saved the codes' }).click()
    await expect(block).toContainText('On.')

    await settings.getByRole('button', { name: 'Sign out' }).click()
    await page.getByLabel('Password', { exact: true }).fill(PASSWORD)
    await page.getByRole('button', { name: 'Sign in' }).click()
    await expect(page.getByRole('heading', { name: 'Enter your code' })).toBeVisible()
    await expectAccessible(page)
    await page.getByLabel('Code', { exact: true }).fill('000000')
    await page.getByRole('button', { name: 'Continue' }).click()
    await expect(page.getByRole('alert')).toContainText('This code is wrong')
    // The step of the first code is used up. The next one is still accepted.
    await page.getByLabel('Code', { exact: true }).fill(totp(secret, 1))
    await page.getByRole('button', { name: 'Continue' }).click()
    await expect(taskbar(page)).toBeVisible()

    await expect(block).toContainText('On.')
    await block.getByRole('button', { name: 'Turn off' }).click()
    const off = page.getByRole('dialog', { name: 'Turn off two-step sign-in' })
    await off.getByLabel('Current password').fill(PASSWORD)
    await off.getByLabel('Code or recovery code').fill(recovery)
    await off.getByRole('button', { name: 'Turn off' }).click()
    await expect(block).toContainText('Off.')
  })
})
