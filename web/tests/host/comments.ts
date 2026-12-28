/**
 * A mocked host for `tests/comments.mjs` and `tests/comments-by-hand.mjs`: a person (`user:mia`,
 * Mia Reviewer) who may edit and comment (or, with `mock.role`, only comment or only view),
 * and the host services that find people to mention (`people.mention`) and tell the people a
 * posted comment mentions (`people.notify`), each call recorded. A PDF chosen in the page's file
 * input opens in the editor (as in dev.html: the hand tests' `openFixture`), and the bytes of the
 * last write (a save) are kept, so a test reads the saved file and opens it again. With
 * `mock.kdmState`, read when a file is opened, the host keeps each document's KDM state by path, as a
 * real host does (capability `kdm-state`), with the comments part written with it (author and mention
 * ids, which a saved PDF does not carry), and a file's stamp is its content's, so a file opened
 * again as it was saved is unchanged since its KDM state was stored (the frame's `fileUnchanged`).
 */
import { mountKit, type KitConnection, type KitionComments } from '@kition/base/host'

type Person = { id: string; name: string }

declare global {
  interface Window {
    mock: {
      /** The people the host knows: `people.mention` finds them by a part of their name. */
      people: Person[]
      /** Each `people.mention` asked, and each `people.notify` told. */
      mentioned: Array<{ query: string; limit?: number }>
      notified: Array<{ people: string[]; message: string; anchor?: unknown }>
      /** The bytes of the last write (a save), base64; null before one. */
      written: string | null
      /**
       * Who the next file opened is opened for: `editor` (the default), `commenter` (the document is
       * read-only for its content and takes comments) or `viewer` (read-only, no comments), as the
       * development host's `role`.
       */
      role: 'editor' | 'commenter' | 'viewer'
      /** Whether the next file opened keeps its KDM state in this host (`host/kdmStateRead`, `host/kdmStateWrite`). */
      kdmState: boolean
      /** The KDM states kept, by path, each with the comments part written with it (UI-R8); `role` is who wrote each one last. */
      kdmStates: Record<string, { snapshot: ArrayBuffer; blobs: ArrayBuffer; fileStamp: string; comments: KitionComments | null; role: 'editor' | 'commenter' | 'viewer' }>
    }
    /** As dev.html's host: the open document's connection, for the hand tests' reads. */
    devHost: { connection: () => KitConnection | null }
  }
}

const ME: Person = { id: 'user:mia', name: 'Mia Reviewer' }
const mock: Window['mock'] = {
  people: [ME, { id: 'user:ada', name: 'Ada Lovelace' }, { id: 'user:bo', name: 'Bo Chen' }],
  mentioned: [],
  notified: [],
  written: null,
  role: 'editor',
  kdmState: false,
  kdmStates: {},
}
window.mock = mock
let connection: KitConnection | null = null
window.devHost = { connection: () => connection }

const frame = document.getElementById('kit') as HTMLIFrameElement
const status = document.getElementById('status') as HTMLElement
const picker = document.getElementById('file') as HTMLInputElement
const theme = { colorScheme: 'light' as const, tokens: { '--kit-primary': '#5645d4', '--kit-surface': '#ffffff', '--kit-surface-muted': '#fafaf9', '--kit-canvas': '#f6f5f4', '--kit-text': '#1a1a1a', '--kit-text-muted': '#5d5b54', '--kit-border': '#e5e3df' } }

const base64 = (bytes: ArrayBuffer) => {
  const view = new Uint8Array(bytes)
  let text = ''
  for (let at = 0; at < view.length; at += 0x8000) text += String.fromCharCode(...view.subarray(at, at + 0x8000))
  return btoa(text)
}

/** A file's stamp from its bytes (FNV-1a and the length): the same bytes, the same stamp. */
const contentStamp = (bytes: ArrayBuffer) => {
  let hash = 0x811c9dc5
  for (const byte of new Uint8Array(bytes)) hash = Math.imul(hash ^ byte, 0x01000193) >>> 0
  return `${bytes.byteLength}-${hash.toString(16)}`
}

async function open(name: string, bytes: ArrayBuffer) {
  connection?.close()
  connection = null
  status.textContent = `opening ${name}…`
  let file = bytes
  let version = 1
  const role = mock.role
  const keeps = mock.kdmState
  const stampOf = () => (keeps ? contentStamp(file) : String(version))
  frame.src = `/index.html?${Date.now()}`
  connection = await mountKit(frame, {
    origin: location.origin,
    host: { name: 'Comment people host', version: '1' },
    document: {
      path: name,
      name,
      bytes: bytes.slice(0),
      version: stampOf(),
      ...(mock.role === 'editor' ? {} : { readOnly: true }),
      comments: { me: ME.id, name: ME.name, canComment: mock.role !== 'viewer' },
    },
    theme,
    locale: 'en-US',
    shortcuts: [],
    ui: { hide: [], modes: { allowed: ['classic'], default: 'classic' } },
    handlers: {
      read: () => ({ bytes: file.slice(0), version: stampOf(), size: file.byteLength }),
      stamp: () => ({ version: stampOf() }),
      write: ({ bytes: written }) => {
        file = written.slice(0)
        mock.written = base64(written)
        version += 1
        return { path: name, version: stampOf() }
      },
      ...(keeps
        ? {
            kdmStateRead: ({ path }: { path: string }) => {
              const kept = mock.kdmStates[path]
              return kept ? { snapshot: kept.snapshot.slice(0), blobs: kept.blobs.slice(0), fileStamp: kept.fileStamp, comments: kept.comments ? structuredClone(kept.comments) : null } : null
            },
            // The comments part goes with the KDM state, in the same write (UI-R8), as the development host keeps it.
            kdmStateWrite: ({ path, snapshot, blobs, fileStamp, comments }: { path: string; snapshot: ArrayBuffer; blobs: ArrayBuffer; fileStamp: string; comments?: KitionComments | null }) => {
              mock.kdmStates[path] = { snapshot: snapshot.slice(0), blobs: blobs.slice(0), fileStamp, comments: comments ? structuredClone(comments) : null, role }
            },
          }
        : {}),
      changed: () => {},
      notify: (notice) => {
        status.textContent = `${notice.level}: ${notice.title}`
      },
      services: {
        'people.mention': ({ query, limit }) => {
          mock.mentioned.push({ query, ...(limit !== undefined ? { limit } : {}) })
          const wanted = query.toLowerCase()
          return { people: mock.people.filter((person) => person.name.toLowerCase().includes(wanted)).slice(0, limit ?? 20) }
        },
        'people.notify': ({ people, message, anchor }) => {
          mock.notified.push({ people: [...people], message, ...(anchor ? { anchor } : {}) })
          return { notified: [...people] }
        },
      },
    },
  })
  status.textContent = `${name} open in ${connection.kit.id} ${connection.kit.version}`
}

picker.addEventListener('change', async () => {
  const chosen = picker.files?.[0]
  if (chosen) await open(chosen.name, await chosen.arrayBuffer())
})
status.textContent = 'ready'
