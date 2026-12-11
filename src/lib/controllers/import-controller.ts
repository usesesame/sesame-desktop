import type { AppStores } from '../stores/app-stores'
import type { ChosenFile, ImportSource } from '../types'
import {
  cancelImport,
  chooseImportFile,
  commitImport,
  previewImportFile,
  recordDiagnostic,
} from '../vault'
import type { FeedbackController } from './feedback-controller'
import type { ModalController } from './modal-controller'
import { BUSY_AFTER_CHECK, type PresenceController } from './presence-controller'

const IMPORT_ASKED_AGAIN = 'The vault changed before Sesame could import. Try again.'

interface ImportControllerOptions {
  stores: AppStores
  feedback: FeedbackController
  modal: ModalController
  presence: PresenceController
  refreshDiagnostics: () => Promise<void>
  selectEntry: (id: string) => Promise<void>
}

export function createImportController({ stores, feedback, modal, presence, refreshDiagnostics, selectEntry }: ImportControllerOptions) {
  const { imports, vault } = stores
  let importSession = 0

  function reset() {
    // Rust owns the parsed secret-bearing rows; cancelling wipes them there.
    void cancelImport()
    imports.patch({ preview: null, importId: '', fileName: '', sourceMenuOpen: false, skipExactDuplicates: true })
  }

  function close() {
    if (imports.value().importing) return
    modal.close('import')
    reset()
  }

  return {
    open() {
      modal.open({ kind: 'import' })
    },
    close,
    reset,
    clearSecrets() {
      // Without reset, a file's worth of credentials stays resident after the lock.
      importSession += 1
      modal.closeAll()
      reset()
      imports.patch({ importing: false })
    },
    chooseSource(source: ImportSource) {
      const hadPreview = Boolean(imports.value().preview)
      if (hadPreview) void cancelImport()
      imports.patch({
        source,
        sourceMenuOpen: false,
        ...(hadPreview ? { preview: null, importId: '', fileName: '' } : {}),
      })
    },
    async chooseFile() {
      feedback.clearError()
      const source = imports.value().source
      let chosen: ChosenFile | null
      try {
        chosen = await chooseImportFile(source)
      } catch (error) {
        feedback.setError(error)
        return
      }
      if (!chosen) return

      imports.patch({ importing: true })
      try {
        const { importId, preview } = await previewImportFile(chosen.token, source)
        imports.patch({ importId, fileName: chosen.fileName, preview })
      } catch (error) {
        void recordDiagnostic('import_preview', 'invalid_file')
        void refreshDiagnostics()
        feedback.setError(error)
      } finally {
        imports.patch({ importing: false })
      }
    },
    async confirm() {
      const pending = imports.value()
      if (!pending.importId || !pending.preview || pending.importing) return
      await commit(pending.importId, pending.skipExactDuplicates, false)
    },
  }

  async function commit(importId: string, skipExactDuplicates: boolean, retried: boolean) {
    const session = importSession
    if (imports.value().importId !== importId) return
    if (imports.value().importing) {
      if (retried) feedback.setError(new Error(BUSY_AFTER_CHECK))
      return
    }
    imports.patch({ importing: true })
    feedback.clearError()
    const since = presence.session()
    try {
      const result = await commitImport(importId, skipExactDuplicates)
      vault.patch({ snapshot: result.snapshot })
      modal.close('import')
      imports.patch({ preview: null, importId: '', fileName: '', sourceMenuOpen: false, skipExactDuplicates: true })
      const skipped = result.skippedExactDuplicates
        ? ` ${result.skippedExactDuplicates} exact ${result.skippedExactDuplicates === 1 ? 'duplicate was' : 'duplicates were'} skipped.`
        : ''
      const undo = result.revisionBackupName ? ` You can undo this by restoring ${result.revisionBackupName}.` : ''
      const notes = result.importedSecureNotes
        ? ` ${result.importedSecureNotes} secure ${result.importedSecureNotes === 1 ? 'note was' : 'notes were'} imported too.`
        : ''
      const cards = result.importedCards
        ? ` ${result.importedCards} ${result.importedCards === 1 ? 'card was' : 'cards were'} imported too.`
        : ''
      const identities = result.importedIdentities
        ? ` ${result.importedIdentities} saved ${result.importedIdentities === 1 ? 'identity was' : 'identities were'} imported too.`
        : ''
      const sshKeys = result.importedSshKeys
        ? ` ${result.importedSshKeys} SSH ${result.importedSshKeys === 1 ? 'key was' : 'keys were'} imported too.`
        : ''
      feedback.showNotice('Import complete', `${result.importedEntries} ${result.importedEntries === 1 ? 'login was' : 'logins were'} imported locally.${notes}${cards}${identities}${sshKeys}${skipped}${undo}`)
      if (result.snapshot.entries[0]) await selectEntry(result.snapshot.entries[0].id)
    } catch (error) {
      if (session !== importSession) return
      if (presence.required(error) && !retried) {
        presence.ask('commit-import', () => {
          if (session === importSession) return commit(importId, skipExactDuplicates, true)
        }, since)
        return
      }
      void recordDiagnostic('import_commit', 'failed')
      void refreshDiagnostics()
      feedback.setError(presence.required(error) ? new Error(IMPORT_ASKED_AGAIN) : error)
    } finally {
      if (session === importSession) imports.patch({ importing: false })
    }
  }
}
