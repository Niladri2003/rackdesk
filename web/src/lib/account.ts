// What this browser keeps about the account: the name for the sign-in page,
// and the data that is stored per username.
import { loadJson, saveJson } from './store'

const LAST_USER = 'rd.lastUser'
// Keys that end with the username. Keep in step with Desktop.tsx and
// favourites.ts.
const PER_USER = ['rd.windows.', 'rd.files.favourites.']

/** The name that signed in last in this browser, for the sign-in page. */
export function lastUsername(): string {
  const name = loadJson(LAST_USER)
  return typeof name === 'string' && name.length > 0 && name.length <= 32 ? name : 'admin'
}

export function rememberUsername(name: string): void {
  saveJson(LAST_USER, name)
}

/** After a username change: the window layout and the favourites follow the
 * account to its new name. */
export function moveAccountData(from: string, to: string): void {
  for (const prefix of PER_USER) {
    const value = loadJson(prefix + from)
    if (value !== null) saveJson(prefix + to, value)
    try {
      localStorage.removeItem(prefix + from)
    } catch {
      // Storage is blocked. Nothing was stored, so nothing is left behind.
    }
  }
  rememberUsername(to)
}
