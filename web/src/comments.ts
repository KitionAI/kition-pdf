import { cornersOf, type Frame } from './page/geometry.ts'

/** One comment of a thread as `comment.list` answers it. */
export type ThreadComment = { id: string | null; author?: string | null; name?: string | null; body?: string | null; created?: string | null }

/** A comment thread as `comment.list` answers it: `KitCommon`'s thread with this kit's own fields. */
export type Thread = {
  id: string | null
  page: number
  index: number
  kind: string
  /** Its position and size on the displayed page. */
  frame?: Frame | null
  /** A text markup's rectangles, one per visible quad. */
  areas?: Frame[]
  /** One object told apart by its member: `{ rgb: '#RRGGBB' }`, `{ gray }` or `{ cmyk }` (fractions from 0 to 1). */
  color?: { rgb: string } | { gray: number } | { cmyk: number[] } | null
  reviewState?: string | null
  resolved?: boolean
  marked?: boolean
  locked?: boolean
  comments?: ThreadComment[]
}

/** What the Comments panel and the page layer need from a thread: its first comment's author, text and time, and its replies. */
export type CommentItem = {
  id: string | null
  page: number
  index: number
  kind: string
  author?: string | null
  contents: string | null
  modified?: string | null
  rects?: number[][]
  rect?: number[] | null
  color?: string | null
  status?: string | null
  locked?: boolean
  replies?: CommentItem[]
}

/** A thread as the panel and the page layer show it. */
export function commentItem(thread: Thread): CommentItem {
  const [first, ...replies] = thread.comments ?? []
  const reply = (comment: ThreadComment): CommentItem => ({ id: comment.id, page: thread.page, index: thread.index, kind: 'note', author: comment.author ?? null, contents: comment.body ?? null, modified: comment.created ?? null })
  return {
    id: thread.id,
    page: thread.page,
    index: thread.index,
    kind: thread.kind,
    author: first?.author ?? null,
    contents: first?.body ?? null,
    modified: first?.created ?? null,
    rect: cornersOf(thread.frame),
    rects: thread.areas?.flatMap((area) => { const corners = cornersOf(area); return corners ? [corners] : [] }),
    // The editor draws and picks RGB colours only.
    color: thread.color && 'rgb' in thread.color ? thread.color.rgb : null,
    status: thread.reviewState ?? null,
    locked: thread.locked,
    replies: replies.map(reply),
  }
}

/** The threads of a `comment.list` answer, as the panel and the page layer show them. */
export function commentItems(answer: unknown): CommentItem[] {
  const threads = answer && typeof answer === 'object' ? (answer as { threads?: unknown }).threads : null
  return Array.isArray(threads) ? (threads as Thread[]).filter((thread) => thread && typeof thread.page === 'number').map(commentItem) : []
}

/** The most characters of a quote (the engine's `comment.list` gives the same). */
export const QUOTE_CHARS = 200

/**
 * Selected text as a thread quotes it, as the engine's `comment.list` reads it from the page:
 * whitespace runs as one space, at most `QUOTE_CHARS` characters, with "…" when there is more.
 */
export function quoteOf(text: string): string {
  const quote = text.replace(/\s+/g, ' ').trim()
  const chars = [...quote]
  return chars.length <= QUOTE_CHARS ? quote : `${chars.slice(0, QUOTE_CHARS).join('')}…`
}

/** The review states `comment.setReviewState` takes, in its order. */
export const STATUSES = ['none', 'accepted', 'rejected', 'cancelled', 'completed'] as const

/** What names a comment thread to the commands that act on one: its id. */
export function commentRef(item: Pick<CommentItem, 'id'>): Record<string, unknown> {
  return { id: item.id }
}

export function sameComment(a: Pick<CommentItem, 'id' | 'page' | 'index'>, b: Pick<CommentItem, 'id' | 'page' | 'index'>) {
  return a.id && b.id ? a.id === b.id : !a.id && !b.id && a.page === b.page && a.index === b.index
}

/** A thread's review state as one of `STATUSES`. */
export function statusOf(item: Pick<CommentItem, 'status'>): (typeof STATUSES)[number] {
  const status = (item.status ?? 'none').toLowerCase()
  return (STATUSES as readonly string[]).includes(status) ? (status as (typeof STATUSES)[number]) : 'none'
}

/** A PDF date (`D:20261127093000+01'00'`, or an ISO date) as a time, or null. */
export function pdfDate(text: string | null | undefined): Date | null {
  if (!text) return null
  // A date without a time zone, `2026-11-20 10:00`, is local time (WebKit's Date does not read
  // that form); `comment.list` answers ISO 8601 in UTC, `2026-11-20T09:00:00Z`.
  const plain = /^(\d{4})-(\d{2})-(\d{2})[ T](\d{2}):(\d{2})(?::(\d{2}))?$/.exec(text.trim())
  if (plain) {
    const [year, month, day, hour, minute, second = '0'] = plain.slice(1).map((part) => part ?? '0')
    const local = new Date(Number(year), Number(month) - 1, Number(day), Number(hour), Number(minute), Number(second))
    return Number.isFinite(local.getTime()) ? local : null
  }
  const match = /^(?:D:)?(\d{4})(\d{2})?(\d{2})?(\d{2})?(\d{2})?(\d{2})?([Zz+-])?(\d{2})?'?(\d{2})?'?$/.exec(text.trim())
  if (!match) {
    const iso = new Date(text)
    return Number.isFinite(iso.getTime()) ? iso : null
  }
  const [year, month = '01', day = '01', hour = '00', minute = '00', second = '00'] = match.slice(1, 7)
  const sign = match[7]
  const offset = sign === '+' || sign === '-' ? (sign === '-' ? -1 : 1) * (Number(match[8] ?? 0) * 60 + Number(match[9] ?? 0)) : 0
  const utc = Date.UTC(Number(year), Number(month) - 1, Number(day), Number(hour), Number(minute), Number(second)) - offset * 60_000
  return Number.isFinite(utc) ? new Date(utc) : null
}

/** When a comment was made, as the panel shows it: relative within a week, else the date. */
export function shownDate(text: string | null | undefined, locale: string, now = Date.now()): string {
  const date = pdfDate(text)
  if (!date) return ''
  const seconds = Math.round((date.getTime() - now) / 1000)
  const relative = new Intl.RelativeTimeFormat(locale, { numeric: 'auto' })
  const ago = Math.abs(seconds)
  if (ago < 60) return relative.format(0, 'second')
  if (ago < 3600) return relative.format(Math.round(seconds / 60), 'minute')
  if (ago < 86_400) return relative.format(Math.round(seconds / 3600), 'hour')
  if (ago < 7 * 86_400) return relative.format(Math.round(seconds / 86_400), 'day')
  return new Intl.DateTimeFormat(locale, { dateStyle: 'medium' }).format(date)
}
