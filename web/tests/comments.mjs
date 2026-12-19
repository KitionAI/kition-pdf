// The Comments panel by hand, end to end, against a mocked host that finds people to mention and
// tells the people a comment mentions (tests/host/comments.html): node tests/comments.mjs [chromium|webkit]
// Real pointer and keys only, on the hand fixture; the host's reads (`comment.list`) check what the
// editor did, and one thread by another person is added through the host's commands as setup.
// - The panel has a search field, the filters Open, Resolved, All and Mine (All at first) and a
//   sort (position, newest). The search narrows the list to the threads whose text, author or place
//   says every word typed; each filter lists its threads; Newest reorders them by their latest
//   comment (pdf.editor.comments-panel/search-filter-sort).
// - Typing "@" in a new comment, a reply, the panel's Edit and the row's edit in place offers the
//   host's people; the comment is posted with its mentions (comment.list), the panel marks them,
//   and the host is told once, with the people mentioned (an edit: the people it adds). Saved, the
//   annotation's /Contents says "@Name" and its /KitionMentions holds each person, name, start and
//   length; opened again, comment.list gives the same mentions (pdf.editor.comments-panel/mentions).
// - A thread's whole life in the panel: new, reply, edit, go to, resolve, delete, save, reopen
//   (pdf.editor.comments-panel/thread-life).
// - The search, filters and sort with the editor's own thread actions (the review state, the text
//   edited in place after a double-click): typing in the search field leaves the comment, the tool
//   and the field being edited alone; a search that hides the row being edited ends that edit, so it
//   does not come back and take the keyboard; a comment chosen on the page that the filter hides is
//   shown with its review state; Next in the newest order chooses the next thread on the page too;
//   resolving the chosen thread under Open keeps it chosen (pdf.editor.comments-panel/with-kit-actions).
// Prints PASS or FAIL per step.
import { inflateSync, constants } from 'node:zlib'
import { openHand } from './hand/harness.mjs'
import { NOTE } from './hand/fixture.mjs'

const which = process.argv[2] ?? 'chromium'
const hand = await openHand('comments', which, { host: 'tests/host/comments.html' })
const { page, kit, step, until, part, finish, mod, status, openFixture, ask, toScreen, settle } = hand

const ME = { id: 'user:mia', name: 'Mia Reviewer' }
const ADA = { id: 'user:ada', name: 'Ada Lovelace' }
const BO = { id: 'user:bo', name: 'Bo Chen' }
const T1 = 'Check the totals'
const T2 = 'Budget figure is off, '

const threads = async () => (await ask('comment.list')).threads ?? []
const saying = async (text) => (await threads()).find((thread) => thread.comments[0]?.body?.startsWith(text))
const mentionOf = (person, body, from = 0) => ({ person: person.id, name: person.name, start: body.indexOf(`@${person.name}`, from), length: person.name.length + 1 })
const same = (a, b) => JSON.stringify(a) === JSON.stringify(b)
/** Mentions with their members in one order, to compare. */
const norm = (list) => (list ?? []).map(({ person, name, start, length }) => ({ person, name, start, length }))
const host = () => page.evaluate(() => ({ mentioned: window.mock.mentioned, notified: window.mock.notified }))

const rows = kit.getByTestId('pdf-comments-panel-thread')
const row = (id) => kit.locator(`[data-testid="pdf-comments-panel-thread"][data-thread="${id}"]`)
/** The threads the panel lists, in its order. */
const listed = () => rows.evaluateAll((list) => list.map((element) => element.dataset.thread))
const selectedRow = () => rows.evaluateAll((list) => list.filter((element) => element.dataset.selected).map((element) => element.dataset.thread))
const search = kit.getByTestId('pdf-comments-panel-search')
const filter = (name) => kit.getByTestId(`pdf-comments-panel-filter-${name}`)
const sort = kit.getByTestId('pdf-comments-panel-sort')
const pressed = async (locator) => (await locator.getAttribute('aria-pressed')) === 'true'
const pageNumber = async () => Number(/^Page (\d+) of/.exec(await status())?.[1] ?? 0)
const until20 = (check) => until(check, 20)

/** Shows the Comments panel (the top bar's comments button). */
async function showPanel() {
  const button = kit.getByTestId('pdf-comments')
  await button.waitFor({ timeout: 10_000 })
  if ((await button.getAttribute('aria-pressed')) !== 'true') await button.click()
  await until(async () => (await rows.count()) > 0, 60)
}

/** Types `text` in the search field from its start, as a person does (select all, then type). */
async function searchFor(text) {
  await search.click()
  await page.keyboard.press(`${mod}+a`)
  if (text) await page.keyboard.type(text)
  else await page.keyboard.press('Backspace')
  await page.waitForTimeout(150)
}

/** Shows page `number` through the page field, as a person types it; nothing is chosen. */
async function showPage(number) {
  await kit.getByTestId('pdf-page-field').click()
  await page.keyboard.press(`${mod}+a`)
  await page.keyboard.type(String(number))
  await page.keyboard.press('Enter')
  await until(async () => (await pageNumber()) === number, 40)
  await settle(400)
}

/**
 * Types `@` + `query` in the field `composer` (its test id's prefix), waits for the host's people,
 * and picks `person`, the one person offered, with the keys (Down, Enter), so the keyboard stays in
 * the field. Answers whether the host was asked for `query` and offered only that person.
 */
async function mention(composer, query, person) {
  await page.keyboard.type(`@${query}`)
  const list = kit.getByTestId(`${composer}-people`)
  const offered = await until(async () => same(await list.getByRole('option').allTextContents(), [person.name]), 40)
  const asked = (await host()).mentioned.some((item) => item.query === query)
  if (offered) {
    await page.keyboard.press('ArrowDown')
    await page.keyboard.press('Enter')
    await until20(async () => (await list.count()) === 0)
  }
  return asked && offered
}

/** A double-click on the text of the thread's first comment in its row (the row's edit in place). */
async function editInPlace(id) {
  const box = await row(id).getByTestId('pdf-comments-panel-thread-body').first().boundingBox()
  await page.mouse.dblclick(box.x + Math.min(box.width / 2, 40), box.y + box.height / 2)
}

// A saved PDF read by its objects: the last definition of each object number wins (an incremental
// save appends), and objects inside object streams are read too.
function pdfObjects(bytes) {
  const text = bytes.toString('latin1')
  const objects = new Map()
  const header = /(\d+)\s+\d+\s+obj\b/g
  for (let match; (match = header.exec(text));) {
    const end = text.indexOf('endobj', header.lastIndex)
    if (end < 0) break
    const body = text.slice(header.lastIndex, end)
    header.lastIndex = end
    objects.set(Number(match[1]), body)
    if (!/\/Type\s*\/ObjStm\b/.test(body)) continue
    const dict = parsePdf(body, 0).value
    const from = body.indexOf('stream') + 'stream'.length
    const data = Buffer.from(body.slice(from).replace(/^\r?\n/, '').replace(/\s*endstream\s*$/, ''), 'latin1')
    const inner = inflateSync(data, { finishFlush: constants.Z_SYNC_FLUSH }).toString('latin1')
    const numbers = inner.slice(0, dict.First).trim().split(/\s+/).map(Number)
    for (let i = 0; i < dict.N; i += 1) {
      const start = dict.First + numbers[i * 2 + 1]
      const stop = i + 1 < dict.N ? dict.First + numbers[i * 2 + 3] : inner.length
      objects.set(numbers[i * 2], inner.slice(start, stop))
    }
  }
  return objects
}

/** One PDF value of `text` at `at`: dictionaries and arrays as objects and arrays, strings decoded, names without their slash. */
function parsePdf(text, at) {
  const space = () => {
    for (;;) {
      while (at < text.length && /[\s\0]/.test(text[at])) at += 1
      if (text[at] !== '%') return
      while (at < text.length && !/[\r\n]/.test(text[at])) at += 1
    }
  }
  const value = () => {
    space()
    if (text.startsWith('<<', at)) {
      at += 2
      const dict = {}
      for (space(); !text.startsWith('>>', at); space()) {
        const key = value()
        dict[key] = value()
      }
      at += 2
      return dict
    }
    if (text[at] === '[') {
      at += 1
      const list = []
      for (space(); text[at] !== ']'; space()) list.push(value())
      at += 1
      return list
    }
    if (text[at] === '(') {
      const bytes = []
      let depth = 0
      for (at += 1; at < text.length; at += 1) {
        const c = text[at]
        if (c === '\\') {
          const next = text[++at]
          const escaped = { n: 10, r: 13, t: 9, b: 8, f: 12 }[next]
          if (escaped !== undefined) bytes.push(escaped)
          else if (/[0-7]/.test(next)) {
            const octal = /^[0-7]{1,3}/.exec(text.slice(at, at + 3))[0]
            bytes.push(parseInt(octal, 8) & 0xff)
            at += octal.length - 1
          } else if (next === '\r' || next === '\n') {
            if (next === '\r' && text[at + 1] === '\n') at += 1
          } else bytes.push(next.charCodeAt(0))
        } else if (c === '(') {
          depth += 1
          bytes.push(40)
        } else if (c === ')') {
          if (depth === 0) break
          depth -= 1
          bytes.push(41)
        } else bytes.push(c.charCodeAt(0))
      }
      at += 1
      return decoded(Buffer.from(bytes))
    }
    if (text[at] === '<') {
      const end = text.indexOf('>', at)
      const hex = text.slice(at + 1, end).replace(/\s/g, '')
      at = end + 1
      return decoded(Buffer.from(hex.length % 2 ? `${hex}0` : hex, 'hex'))
    }
    if (text[at] === '/') {
      const name = /^\/[^\s/<>[\]()%]*/.exec(text.slice(at))[0]
      at += name.length
      return name.slice(1).replace(/#([0-9a-fA-F]{2})/g, (_, code) => String.fromCharCode(parseInt(code, 16)))
    }
    const word = /^[^\s/<>[\]()%]+/.exec(text.slice(at))?.[0] ?? ''
    at += word.length
    // An indirect reference (`12 0 R`) reads as its object number.
    const reference = /^\s+\d+\s+R\b/.exec(text.slice(at))
    if (/^\d+$/.test(word) && reference) {
      at += reference[0].length
      return { ref: Number(word) }
    }
    return word === 'true' ? true : word === 'false' ? false : word === 'null' ? null : Number(word)
  }
  return { value: value(), end: at }
}

/** A PDF text string: UTF-16BE after its byte order mark, UTF-8 after its own, else one byte a character. */
function decoded(bytes) {
  if (bytes[0] === 0xfe && bytes[1] === 0xff) {
    let out = ''
    for (let i = 2; i + 1 < bytes.length; i += 2) out += String.fromCharCode((bytes[i] << 8) | bytes[i + 1])
    return out
  }
  if (bytes[0] === 0xef && bytes[1] === 0xbb && bytes[2] === 0xbf) return bytes.subarray(3).toString('utf8')
  return bytes.toString('latin1')
}

/** The value of an object's body, or null where this small reader does not follow it. */
const valueOf = (body) => {
  try {
    return parsePdf(body, 0).value
  } catch {
    return null
  }
}

/**
 * The annotations on the pages of a saved PDF (those a page's /Annots names: a deleted one is no
 * more on its page) that hold mentions: their text and their /KitionMentions, in this test's shape.
 */
function savedMentions(bytes) {
  const objects = pdfObjects(bytes)
  const onPages = new Set()
  for (const body of objects.values()) {
    if (!/\/Type\s*\/Page\b/.test(body)) continue
    const dict = valueOf(body)
    if (dict?.Type !== 'Page') continue
    const annots = dict.Annots?.ref !== undefined ? valueOf(objects.get(dict.Annots.ref) ?? '') : dict.Annots
    for (const item of Array.isArray(annots) ? annots : []) if (item?.ref !== undefined) onPages.add(item.ref)
  }
  const found = []
  for (const [number, body] of objects) {
    if (!onPages.has(number) || !body.includes('/KitionMentions')) continue
    const dict = valueOf(body)
    if (!dict || typeof dict !== 'object' || !Array.isArray(dict.KitionMentions)) continue
    found.push({
      contents: dict.Contents,
      mentions: dict.KitionMentions.map((item) => ({ person: item.Person, name: item.Name, start: item.Start, length: item.Length })),
    })
  }
  return found
}

/** What must stay the same through a save and a reopen: each thread's page, state and comments. */
const kept = (list) => list.map((thread) => ({ page: thread.page, resolved: thread.resolved === true, comments: thread.comments.map(({ author, name, body, mentions }) => ({ author, name, body, mentions: norm(mentions) })) }))

try {
  await openFixture()
  await showPanel()
  const fixture = (await threads()).find((thread) => thread.comments[0]?.body === NOTE.contents)
  await step('(setup) the fixture\'s note is listed', !!fixture, JSON.stringify(await threads()))

  await part('the panel\'s search, filters and sort', async () => {
    await step('the panel has a search field', await search.isVisible())
    const names = []
    for (const name of ['open', 'resolved', 'all', 'mine', 'unread']) if ((await filter(name).count()) === 1) names.push(name)
    await step('the filters are Open, Resolved, All and Mine', same(names, ['open', 'resolved', 'all', 'mine']), JSON.stringify(names))
    await step('All is the filter at first', await pressed(filter('all')))
    const options = await sort.evaluate((element) => [...element.options].map((option) => option.value))
    await step('the sort offers position and newest, position at first', same(options, ['position', 'newest']) && (await sort.inputValue()) === 'position', JSON.stringify([options, await sort.inputValue()]))
  })

  let t1 = null
  await part('a new comment mentions a person', async () => {
    // A press on page 1 first gives the new comment its place (a field with nothing chosen waits
    // for one: plan 5.2 D5).
    const place = await toScreen(0, 72, 72)
    await page.mouse.click(place.x, place.y)
    await settle(200)
    await kit.getByTestId('pdf-comments-panel-new').click()
    const field = kit.getByTestId('pdf-comments-panel-composer-input')
    await field.waitFor({ timeout: 10_000 })
    await field.click()
    await page.keyboard.type(`${T1} `)
    await step('"@" in a new comment offers the host\'s people', await mention('pdf-comments-panel-composer', 'Ad', ADA))
    await step('the name picked is written in the text', (await field.inputValue()) === `${T1} @${ADA.name} `, JSON.stringify(await field.inputValue()))
    await kit.getByTestId('pdf-comments-panel-composer-send').click()
    await until(async () => !!(await saying(T1)), 60)
    t1 = await saying(T1)
    const body = `${T1} @${ADA.name}`
    await step('the comment is posted with its mention', t1?.comments[0].body === body && same(norm(t1?.comments[0].mentions), [mentionOf(ADA, body)]), JSON.stringify(t1?.comments[0]))
    const written = Date.parse(t1?.comments[0].created ?? '')
    await step('a comment made in the editor says when it was written', Math.abs(written - Date.now()) < 5 * 60_000, JSON.stringify(t1?.comments[0].created))
    await step('the comment is the host\'s person\'s', t1?.comments[0].author === ME.id && t1?.comments[0].name === ME.name, JSON.stringify(t1?.comments[0]))
    const marked = row(t1.id).locator(`.kui-comment-mention[data-person="${ADA.id}"]`)
    await until20(async () => (await marked.count()) === 1)
    await step('the panel marks the mention', (await marked.count()) === 1 && (await marked.textContent()) === `@${ADA.name}`)
    await page.waitForTimeout(500)
    const { notified } = await host()
    await step('the host is told once, with the person mentioned', notified.length === 1 && same(notified[0].people, [ADA.id]) && notified[0].message === body, JSON.stringify(notified))
  })

  // Setup: a thread by another person on page 3, a second later, that mentions the person; resolved.
  await page.waitForTimeout(1100)
  const t2Body = `${T2}@${ME.name}`
  await ask('comment.add', { page: 3, at: [100, 100], body: t2Body, author: BO.id, name: BO.name, mentions: [mentionOf(ME, t2Body)] })
  let t2 = await saying(T2)
  if (t2) await ask('comment.resolve', { id: t2.id })
  await until(async () => (await saying(T2))?.resolved === true && (await listed()).includes(t2.id), 60)
  t2 = await saying(T2)
  await step('(setup) a resolved thread by another person that mentions the person', t2?.resolved === true && same(norm(t2?.comments[0].mentions), [mentionOf(ME, t2Body)]), JSON.stringify(t2))
  const position = [t1?.id, t2?.id, fixture?.id]

  await part('search', async () => {
    await step('(setup) no thread is selected', (await selectedRow()).length === 0, JSON.stringify(await selectedRow()))
    await searchFor('budget')
    await until20(async () => same(await listed(), [t2.id]))
    await step('a word of a thread\'s text lists only that thread', same(await listed(), [t2.id]), JSON.stringify(await listed()))
    await searchFor('lovelace totals')
    await until20(async () => same(await listed(), [t1.id]))
    await step('every word typed must be in the thread', same(await listed(), [t1.id]), JSON.stringify(await listed()))
    await searchFor(NOTE.author)
    await until20(async () => same(await listed(), [fixture.id]))
    await step('an author\'s name finds their threads', same(await listed(), [fixture.id]), JSON.stringify(await listed()))
    await searchFor('page 3')
    await until20(async () => same(await listed(), [t2.id]))
    await step('the place a thread is on finds it', same(await listed(), [t2.id]), JSON.stringify(await listed()))
    await searchFor('nothing like this')
    await until20(async () => (await listed()).length === 0)
    await step('a search that matches nothing lists nothing', (await listed()).length === 0, JSON.stringify(await listed()))
    await searchFor('')
    await until20(async () => same(await listed(), position))
    await step('an empty search lists every thread again', same(await listed(), position), JSON.stringify(await listed()))
  })

  await part('filters', async () => {
    const expect = { open: [t1.id, fixture.id], resolved: [t2.id], mine: [t1.id, t2.id], all: position }
    for (const [name, ids] of Object.entries(expect)) {
      await filter(name).click()
      await until20(async () => same(await listed(), ids))
      await step(`the filter ${name} lists its threads`, (await pressed(filter(name))) && same(await listed(), ids), JSON.stringify(await listed()))
    }
  })

  await part('sort', async () => {
    const list = await threads()
    const newest = (thread) => Math.max(...thread.comments.map((comment) => Date.parse(comment.created) || 0), 0)
    const expected = position.map((id) => list.find((thread) => thread.id === id)).sort((a, b) => newest(b) - newest(a)).map((thread) => thread.id)
    await step('(setup) newest first is another order than the document\'s', !same(expected, position), JSON.stringify(expected))
    await sort.selectOption('newest')
    await until20(async () => same(await listed(), expected))
    await step('Newest lists the threads by their latest comment', same(await listed(), expected), JSON.stringify(await listed()))
    await sort.selectOption('position')
    await until20(async () => same(await listed(), position))
    await step('Position lists them in the document\'s order again', same(await listed(), position), JSON.stringify(await listed()))
  })

  await part('a chosen comment that the filter hides', async () => {
    // The fixture's note's page in view, nothing chosen; the filter Resolved hides the note.
    await showPage(NOTE.page)
    await step('(setup) nothing is chosen', (await selectedRow()).length === 0, JSON.stringify(await selectedRow()))
    await filter('resolved').click()
    await until20(async () => same(await listed(), [t2.id]))
    await step('(setup) the filter Resolved hides the note', same(await listed(), [t2.id]), JSON.stringify(await listed()))
    // The note chosen on the page: the panel shows it, chosen, with the editor's review state.
    const at = await toScreen(NOTE.page - 1, 510, 82)
    await page.mouse.click(at.x, at.y)
    await until(async () => same(await selectedRow(), [fixture.id]), 40)
    await step('a comment chosen on the page shows in the panel though the filter hid it', same(await selectedRow(), [fixture.id]) && (await pressed(filter('all'))), JSON.stringify([await selectedRow(), await listed()]))
    const state = row(fixture.id).getByTestId('pdf-comment-set-status')
    await until20(async () => (await state.count()) === 1)
    await step('its row has the review state', (await state.count()) === 1)
    await state.selectOption('accepted')
    await until(async () => (await saying(NOTE.contents))?.reviewState === 'accepted', 60)
    await step('the review state set there is the chosen comment\'s', (await saying(NOTE.contents))?.reviewState === 'accepted', JSON.stringify(await saying(NOTE.contents)))
  })

  await part('a reply mentions a person', async () => {
    await row(t1.id).click()
    await until(async () => (await pageNumber()) === 1, 40)
    await step('choosing a thread goes to its page', (await pageNumber()) === 1, await status())
    const field = kit.getByTestId('pdf-comments-panel-thread-reply-input')
    await field.click()
    await page.keyboard.type('Thanks ')
    await step('"@" in a reply offers the host\'s people', await mention('pdf-comments-panel-thread-reply', 'b', BO))
    await page.keyboard.type('will do')
    await kit.getByTestId('pdf-comments-panel-thread-reply-send').click()
    const body = `Thanks @${BO.name} will do`
    await until(async () => (await saying(T1))?.comments.some((comment) => comment.body === body), 60)
    const reply = (await saying(T1))?.comments.find((comment) => comment.body === body)
    await step('the reply is posted with its mention', same(norm(reply?.mentions), [mentionOf(BO, body)]), JSON.stringify(reply))
    await page.waitForTimeout(500)
    const { notified } = await host()
    await step('the host is told of the reply\'s person, once', notified.length === 2 && same(notified[1].people, [BO.id]) && notified[1].message === body, JSON.stringify(notified))
  })

  await part('the row\'s edit in place mentions a person', async () => {
    // A double-click on the chosen thread's first comment opens the editor's own field in its row.
    await editInPlace(t1.id)
    const field = kit.getByTestId('pdf-comment-edit-input')
    await until20(async () => (await field.count()) === 1)
    await step('(setup) a double-click edits the comment in place', (await field.count()) === 1 && (await field.inputValue()) === `${T1} @${ADA.name}`, (await field.count()) ? await field.inputValue() : 'no field')
    await page.keyboard.press('End')
    await page.keyboard.type(' and ')
    await step('"@" in the edit in place offers the host\'s people', await mention('pdf-comment-edit', 'Chen', BO))
    await kit.getByTestId('pdf-comment-edit-send').click()
    const body = `${T1} @${ADA.name} and @${BO.name}`
    await until(async () => (await saying(T1))?.comments[0].body === body, 60)
    const comment = (await saying(T1))?.comments[0]
    await step('the edit keeps the first mention and adds the new one', comment?.body === body && same(norm(comment?.mentions), [mentionOf(ADA, body), mentionOf(BO, body)]), JSON.stringify(comment))
    const marks = row(t1.id).getByTestId('pdf-comments-panel-thread-comment').first().locator('.kui-comment-mention')
    await until20(async () => (await marks.count()) === 2)
    await step('the panel marks both mentions', same(await marks.evaluateAll((list) => list.map((element) => element.dataset.person)), [ADA.id, BO.id]))
    await page.waitForTimeout(500)
    const { notified } = await host()
    await step('the host is told only of the person the edit adds', notified.length === 3 && same(notified[2].people, [BO.id]), JSON.stringify(notified))
  })

  await part('the panel\'s Edit mentions a person', async () => {
    // The one permission rule (KitCommon CM-C12): a comment's text is its author's to edit, so the
    // panel offers no Edit on another person's comment (the fixture's note) and the person edits
    // their own reply.
    await row(fixture.id).click()
    await until(async () => (await pageNumber()) === NOTE.page, 40)
    await step('the panel offers no Edit on another person\'s comment', (await row(fixture.id).getByTestId('pdf-comments-panel-thread-edit').count()) === 0)
    await row(t1.id).click()
    await until(async () => (await pageNumber()) === 1, 40)
    const before = `Thanks @${BO.name} will do`
    await row(t1.id).getByTestId('pdf-comments-panel-thread-edit').nth(1).click()
    const field = kit.getByTestId('pdf-comments-panel-thread-editor-input')
    await field.waitFor({ timeout: 5000 })
    await page.keyboard.press('End')
    await page.keyboard.type(' ')
    await step('"@" in the panel\'s Edit offers the host\'s people', await mention('pdf-comments-panel-thread-editor', 'love', ADA))
    await kit.getByTestId('pdf-comments-panel-thread-editor-send').click()
    const body = `${before} @${ADA.name}`
    await until(async () => (await saying(T1))?.comments.some((comment) => comment.body === body), 60)
    const comment = (await saying(T1))?.comments.find((each) => each.body === body)
    await step('the edited comment has its mention', same(norm(comment?.mentions), [mentionOf(BO, body), mentionOf(ADA, body)]), JSON.stringify(comment))
    await page.waitForTimeout(500)
    const { notified } = await host()
    await step('the host is told of the person the edit adds', notified.length === 4 && same(notified[3].people, [ADA.id]), JSON.stringify(notified))
  })

  await part('the search with the edit in place', async () => {
    await row(t1.id).click()
    await until(async () => (await pageNumber()) === 1, 40)
    const before = await saying(T1)
    const count = (await threads()).length
    await editInPlace(t1.id)
    const field = kit.getByTestId('pdf-comment-edit-input')
    await until20(async () => (await field.count()) === 1)
    await page.keyboard.press('End')
    await page.keyboard.type(' soon')
    // A search that keeps the row: the field keeps what was typed in it; the keys typed in the
    // search are not the editor's shortcuts (H is the hand tool) and Backspace deletes no comment.
    await searchFor('the totals')
    await page.keyboard.press('Backspace')
    await until20(async () => same(await listed(), [t1.id]))
    await step('a search that keeps the row keeps the field and what was typed in it', same(await listed(), [t1.id]) && (await field.count()) === 1 && (await field.inputValue()).endsWith(' soon'), (await field.count()) ? await field.inputValue() : 'no field')
    await step('typing in the search field changes no tool', (await pressed(kit.getByTestId('pdf-tool-select'))) && !(await pressed(kit.getByTestId('pdf-tool-hand'))))
    await step('Backspace in the search field deletes no comment', (await threads()).length === count)
    await step('the row is still the chosen one, with its review state', same(await selectedRow(), [t1.id]) && (await row(t1.id).getByTestId('pdf-comment-set-status').count()) === 1)
    // A search that hides the row: its edit ends, nothing is sent.
    await searchFor('budget')
    await until20(async () => same(await listed(), [t2.id]))
    await step('a search that hides the row being edited hides its field', (await field.count()) === 0 && same(await listed(), [t2.id]), JSON.stringify(await listed()))
    await searchFor('')
    await until20(async () => same(await listed(), position))
    await page.waitForTimeout(300)
    await page.keyboard.type('x')
    const typed = await search.inputValue()
    await step('the row comes back without the field, and the keyboard stays in the search', (await field.count()) === 0 && typed === 'x', JSON.stringify([await field.count(), typed]))
    await step('the hidden edit sent nothing', same(kept([await saying(T1)]), kept([before])), JSON.stringify((await saying(T1))?.comments[0]))
    await searchFor('')
    await until20(async () => same(await listed(), position))
    // Under a filter, the edit in place still edits the row it was opened on.
    await filter('mine').click()
    await until20(async () => same(await listed(), [t1.id, t2.id]))
    await editInPlace(t1.id)
    await until20(async () => (await field.count()) === 1)
    await page.keyboard.press('End')
    await page.keyboard.type(' today')
    await kit.getByTestId('pdf-comment-edit-send').click()
    const body = `${before.comments[0].body} today`
    await until(async () => (await saying(T1))?.comments[0].body === body, 60)
    const comment = (await saying(T1))?.comments[0]
    await step('under the filter Mine the edit in place edits its own row, its mentions kept', comment?.body === body && same(norm(comment?.mentions), norm(before.comments[0].mentions)), JSON.stringify(comment))
    await filter('all').click()
    await until20(async () => same(await listed(), position))
  })

  await part('Next in the newest order', async () => {
    await sort.selectOption('newest')
    await until20(async () => (await listed()).length === 3)
    const order = await listed()
    const list = await threads()
    await row(order[0]).click()
    const pageOf = (id) => list.find((thread) => thread.id === id)?.page
    await until(async () => (await pageNumber()) === pageOf(order[0]), 40)
    await kit.getByTestId('pdf-comments-panel-next').click()
    await until(async () => same(await selectedRow(), [order[1]]) && (await pageNumber()) === pageOf(order[1]), 40)
    await step('Next chooses the next thread of the newest order, and its page shows', same(await selectedRow(), [order[1]]) && (await pageNumber()) === pageOf(order[1]), JSON.stringify([order, await selectedRow(), await status()]))
    await until20(async () => (await row(order[1]).getByTestId('pdf-comment-set-status').count()) === 1)
    await step('the review state goes with it', (await row(order[1]).getByTestId('pdf-comment-set-status').count()) === 1 && (await kit.getByTestId('pdf-comment-set-status').count()) === 1)
    await sort.selectOption('position')
    await until20(async () => same(await listed(), position))
  })

  await part('resolving the chosen thread under Open', async () => {
    await filter('all').click()
    await row(t1.id).click()
    await until(async () => same(await selectedRow(), [t1.id]), 40)
    await filter('open').click()
    await until20(async () => (await pressed(filter('open'))) && (await listed()).includes(t1.id))
    await row(t1.id).getByTestId('pdf-comments-panel-thread-resolve').first().click()
    await until(async () => (await saying(T1))?.resolved === true, 60)
    await step('the panel resolves the thread', (await saying(T1))?.resolved === true)
    await until20(async () => (await row(t1.id).getByTestId('pdf-comment-set-status').count()) === 1)
    await step('the resolved thread stays chosen and shown, with its review state', same(await selectedRow(), [t1.id]) && (await kit.getByTestId('pdf-comment-outline').count()) === 1 && (await row(t1.id).getByTestId('pdf-comment-set-status').inputValue()) === 'completed', JSON.stringify([await selectedRow(), await listed()]))
    await filter('all').click()
    await until20(async () => same(await listed(), position))
  })

  await part('delete, save and open again', async () => {
    await row(t2.id).click()
    await until(async () => (await pageNumber()) === 3, 40)
    await row(t2.id).getByTestId('pdf-comments-panel-thread-delete').first().click()
    await until(async () => !(await saying(T2)), 60)
    await step('the panel deletes the chosen thread', !(await saying(T2)) && !(await listed()).includes(t2.id), JSON.stringify(await listed()))
    const before = await threads()
    await page.evaluate(() => window.devHost.connection().save())
    await until(() => page.evaluate(() => window.mock.written !== null), 100)
    const written = await page.evaluate(() => window.mock.written)
    await step('the document is saved', !!written)
    const saved = savedMentions(Buffer.from(written ?? '', 'base64'))
    const t1Body = before.find((thread) => thread.id === t1.id)?.comments[0]
    const reply = before.find((thread) => thread.id === t1.id)?.comments.find((comment) => comment.body.startsWith('Thanks'))
    const wanted = [t1Body, reply].map((comment) => ({ contents: comment?.body, mentions: norm(comment?.mentions) }))
    const has = (item) => saved.some((entry) => entry.contents === item.contents && same(entry.mentions, item.mentions))
    await step('saved, each comment that mentions people says "@Name" in /Contents and holds them in /KitionMentions', wanted.every(has) && saved.length === 2, JSON.stringify(saved))
    await step('(setup) the saved mentions are person, name, start and length', saved.every((entry) => entry.mentions.every((item) => typeof item.person === 'string' && typeof item.name === 'string' && Number.isInteger(item.start) && Number.isInteger(item.length))), JSON.stringify(saved))

    await openFixture(Buffer.from(written, 'base64'))
    await showPanel()
    const after = await threads()
    await step('opened again, every thread is there as it was saved', same(kept(after), kept(before)), JSON.stringify([kept(before), kept(after)]))
    const again = after.find((thread) => thread.comments[0]?.body?.startsWith(T1))
    await step('with its mentions, in comment.list', same(again?.comments.map((comment) => norm(comment.mentions)), before.find((thread) => thread.id === t1.id)?.comments.map((comment) => norm(comment.mentions))), JSON.stringify(again?.comments))
    const marks = row(again.id).getByTestId('pdf-comments-panel-thread-comment').first().locator('.kui-comment-mention')
    await until20(async () => (await marks.count()) === 2)
    await step('and marked in the panel', same(await marks.evaluateAll((list) => list.map((element) => element.dataset.person)), [ADA.id, BO.id]))
  })
} finally {
  await finish()
}
