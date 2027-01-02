// Going to a page is not put back, by hand: node tests/hand/page-jumps.mjs [chromium|webkit]
// Real pointer and keys only, on the hand fixture with its marks and bookmarks. A page far from the one in view is drawn a
// moment after the jump, and until then the canvas still shows, and may tell of once more, the page that was left. Every
// way to a page is taken many times, one jump straight after another as a quick hand does it: the page number (typed, a
// bookmark, a thumbnail, Next Comment, a link with the way back and forward, Home and End, Page Down with a page at a
// time) goes to each page asked for and never back to the one before.
// The page number is read every frame, as a person sees it. Prints PASS or FAIL per step.
import { MARKS, NOTE, PAGES, handPdf } from './fixture.mjs'
import { openHand } from './harness.mjs'

const which = process.argv[2] ?? 'chromium'
const hand = await openHand('hand-page-jumps', which)
const { page, kit, frame, step, until, part, finish, mod, openFixture, inspect, settle, toScreen } = hand

/** From now on, each page number the status bar shows is kept once, in order. */
const watch = () => frame().evaluate(() => {
  const mine = {}
  window.pagesShown = { mine, list: [] }
  const look = () => {
    if (window.pagesShown?.mine !== mine) return
    const now = Number(/^Page (\d+) of/.exec(document.querySelector('[data-testid="pdf-status"]')?.textContent ?? '')?.[1])
    if (now && window.pagesShown.list.at(-1) !== now) window.pagesShown.list.push(now)
    requestAnimationFrame(look)
  }
  look()
})
const shown = () => frame().evaluate(() => window.pagesShown.list)
/**
 * Goes from `start` to each page of `list` with `go(page, index)`, the next as soon as a frame showed the one before, and
 * compares the page numbers shown with the pages asked for (two in a row on one page are one number).
 */
const through = async (name, start, list, go) => {
  await settle()
  await watch()
  for (const [index, to] of list.entries()) {
    await go(to, index)
    await until(async () => (await shown()).at(-1) === to, 30)
  }
  await settle()
  const [was, asked] = [await shown(), [start, ...list].filter((to, index, all) => to !== all[index - 1])]
  const extra = Math.max(0, was.length - asked.length)
  await step(name, JSON.stringify(was) === JSON.stringify(asked), `${list.length} jumps, ${extra} page numbers too many: ${was.join(' ')}`)
}
const typePage = async (n) => {
  await kit.getByTestId('pdf-page-field').click()
  await page.keyboard.press(`${mod}+a`)
  await page.keyboard.type(String(n))
  await page.keyboard.press('Enter')
}
const times = (count, list) => Array.from({ length: count }, () => list).flat()

try {
  await openFixture(handPdf({ marks: true, outline: true }))

  await part('a page typed', async () => {
    await through('a page typed in the field is the page shown, and stays it', 1, times(4, [4, 7, 2, 6, 3, 5]), (to) => typePage(to))
  })

  await part('bookmarks', async () => {
    await typePage(1)
    const row = (title) => kit.getByTestId('pdf-bookmark').filter({ hasText: title })
    const titles = { 1: 'Part one', 3: 'Chapter 2', 5: 'Part two' }
    await through('a bookmark goes to its page, and it stays', 1, times(6, [5, 3, 1]), (to) => row(titles[to]).click())
  })

  await part('thumbnails', async () => {
    await kit.getByTestId('pdf-panel-pages').click()
    await typePage(1)
    await through('a thumbnail goes to its page, and it stays', 1, times(6, [3, 2, 4, 2]), (to) => kit.getByTestId(`pdf-thumb-${to - 1}`).click())
  })

  await part('a link, and back', async () => {
    await typePage(1)
    await settle()
    const [x0, y0, x1, y1] = MARKS.pageLink.rect
    const at = await toScreen(0, (x0 + x1) / 2, 792 - (y0 + y1) / 2)
    await through('a link goes to its page, Alt+Left back and Alt+Right forward, and each stays', 1, [MARKS.pageLink.to, ...times(8, [1, MARKS.pageLink.to])], async (to, index) => {
      if (index === 0) await page.mouse.click(at.x, at.y)
      else await page.keyboard.press(to === 1 ? 'Alt+ArrowLeft' : 'Alt+ArrowRight')
    })
  })

  await part('the ends', async () => {
    await typePage(1)
    await through('End goes to the last page and Home to the first, and each stays', 1, times(8, [PAGES, 1]), (to) => page.keyboard.press(to === 1 ? 'Home' : 'End'))
  })

  await part('comments', async () => {
    await typePage(1)
    await settle()
    await kit.getByTestId('ribbon-tab-comment').click()
    const next = kit.getByTestId('pdf-cmd-comment.next').first()
    // The comments of the file, in order: two on page 2, one on page 6, one on page 8.
    await through('Next Comment goes to each comment\'s page, and it stays', 1, times(4, [2, 2, NOTE.page, 8]), () => next.click())
  })

  await part('a page at a time', async () => {
    await kit.getByTestId('ribbon-tab-home').click()
    await typePage(1)
    await kit.getByTestId('pdf-status-continuous').click()
    await until(async () => (await inspect()).layout?.continuous === false, 40)
    await page.keyboard.press(`${mod}+0`)
    await through('with a page at a time, Page Down and Page Up go a page each, and it stays', 1, times(3, [2, 3, 4, 5, 6, 5, 4, 3, 2, 1]), (to, index) => page.keyboard.press(index % 10 < 5 ? 'PageDown' : 'PageUp'))
    await through('with a page at a time, a page typed is the page shown, and stays it', 1, times(3, [4, 7, 2, 6, 3, 5]), (to) => typePage(to))
  })
} finally {
  await finish()
}
