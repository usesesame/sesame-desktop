import { pathToFileURL } from 'node:url'

export const INSECURE_UPDATE_SETTINGS = ['SESAME_ALLOW_INSECURE_UPDATE_LOOPBACK']

export function insecureUpdateSettings(environment) {
  return INSECURE_UPDATE_SETTINGS.filter((name) => environment[name] !== undefined)
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const found = insecureUpdateSettings(process.env)
  if (found.length > 0) {
    console.error(`${found.join(', ')} is set, so this build would accept update manifests over plain HTTP from loopback. A release build must not.`)
    process.exit(1)
  }
  console.log('No setting that weakens update transport is present.')
}
