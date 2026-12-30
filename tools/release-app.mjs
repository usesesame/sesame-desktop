import path from 'node:path'

export const releasedPlatforms = ['linux', 'windows']
export const billOfMaterials = { artifact: 'sesame-native', crate: 'sesame-lattice' }

export const builtPackages = (root = path.resolve(import.meta.dirname, '..')) => path.join(root, 'src-lattice', 'target', 'bundle', 'release', 'bundle')

export function assertSbomOfApp(sbom, version) {
  const { artifact, crate } = billOfMaterials
  const described = sbom?.metadata?.component
  const listed = (sbom?.components ?? []).some((component) => component?.name === crate && component.version === version)
  if (described?.name !== artifact || described.version !== version || !listed) {
    throw new Error(`The bill of materials does not describe version ${version} of the app.`)
  }
  return sbom
}
