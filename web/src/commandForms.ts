/**
 * What a person is asked for a command, and which commands are an agent's alone. The engine's schema says
 * what a command takes; it is written for an agent, which reads numbers and positions from one command and gives
 * them to the next. Here a person gets the parameters that make sense to one, by names they know: what the
 * document has is chosen from a list (`choose`), a command that can do nothing without a value asks for it although
 * its schema can do without (`asks`, `needs`, `oneOf`), and what takes JSON is not asked for. The commands, their
 * ids, parameters and answers are the same for an agent.
 */

/**
 * The commands with nothing to show a person, or whose place for a person is another one (the pages, a side panel,
 * the clipboard, Export, the frame's Properties): they are not on the ribbon, in the menus or in the command palette.
 */
export const AGENT_COMMANDS: ReadonlySet<string> = new Set([
  // Read the document for the next command; the side panels and the pages show the same.
  'action.list', 'bookmark.list', 'comment.list', 'comment.previewImage', 'content.list', 'file.inspect', 'file.listRevisions', 'form.listActions', 'form.listFields',
  'accessibility.listFigures', 'link.list', 'measure.getInfo', 'measure.list', 'measure.setSnap', 'object.list', 'page.listImages', 'page.render', 'text.extract', 'text.listLines', 'text.listParagraphs', 'text.select',
  // Take JSON, or are done by hand on the page: a comment is dragged, a form is filled in where it is.
  'comment.move', 'form.fill', 'form.setActions', 'object.move',
  // Opens its document beside this one, where the editor does not show it: the host makes a new file.
  'file.new',
])

type Typed = Readonly<Record<string, string>>

/** Something the document has, by the name a person knows it by. */
export type Choice = {
  label: string
  /** The parameters it gives the command. */
  params: Record<string, unknown>
  /** How it is now, by parameter: the form's other fields start from it. */
  now?: Record<string, unknown>
}

/** Reads the document for a list of choices: a read-only command's answer. */
export type Read = (command: string, params?: Record<string, unknown>) => Promise<unknown>
type Say = { t: (key: string, values?: Record<string, string>) => string; p: (english: string) => string }

export type Choose = {
  load: (read: Read, at: { page: number }, say: Say) => Promise<Choice[]>
  /** What a person is told when there is nothing to choose from (a key of the strings). */
  none: string
  /** May be left empty. */
  optional?: true
  /** A box each, all on, and their values together in the one parameter they give. */
  several?: true
  /** Which one is chosen as the form opens, when not the first. */
  first?: (read: Read) => Promise<(choice: Choice) => boolean>
}

export type CommandForm = {
  /** What is asked, in order: parameters of the command and keys of `choose`. Its other parameters are an agent's. */
  fields: readonly string[]
  /** Asks although the command runs without a value. */
  asks?: true
  /** What must be given although the schema does not say so, and of which at least one must be. */
  needs?: readonly string[]
  oneOf?: readonly string[]
  /** When a field belongs in the form, by what is typed (and how the thing chosen is); it is not sent otherwise. */
  when?: Readonly<Record<string, (typed: Typed) => boolean>>
  /** The English names of fields, and of an enum's choices, where `PARAM_LABELS` and `CHOICE_LABELS` have another. */
  names?: Readonly<Record<string, string>>
  choices?: Readonly<Record<string, Readonly<Record<string, string>>>>
  /** What fields start with. */
  start?: Readonly<Record<string, unknown>>
  /** `pages` starts empty, which is every page. */
  everyPage?: true
  /** Passwords: hidden as they are typed, and typed twice. */
  secret?: readonly string[]
  /** The fields show how things are now, and only what is changed is sent; nothing runs before something is. */
  changes?: true
  /** Reads how things are now, where nothing is chosen from a list. */
  present?: (read: Read) => Promise<Record<string, unknown>>
  choose?: Readonly<Record<string, Choose>>
  /** What the form says above its fields (a key of the strings). */
  note?: string
}

type Item = Record<string, unknown>
const listOf = (answer: unknown, key: string): Item[] => {
  const list = (answer as Item | null)?.[key]
  return Array.isArray(list) ? list : []
}
const short = (text: unknown) => {
  const line = String(text ?? '').replace(/\s+/g, ' ').trim()
  return line.length > 60 ? `${line.slice(0, 59)}…` : line
}
const sizeOf = (item: Item) => {
  const { width, height } = (item.frame ?? {}) as { width?: number; height?: number }
  return `${Math.round(width ?? 0)} × ${Math.round(height ?? 0)}`
}

const bookmarks = (gives: 'path' | 'parent'): Choose => ({
  none: 'noBookmarks',
  ...(gives === 'parent' ? { optional: true as const } : {}),
  load: async (read) => {
    const choices: Choice[] = []
    const add = (list: Item[], depth: number) => {
      for (const item of list) {
        choices.push({ label: `${'\u00a0\u00a0'.repeat(depth)}${short(item.title)}`, params: { [gives]: item.path }, ...(gives === 'path' ? { now: { title: item.title, ...(item.page ? { page: item.page } : {}) } } : {}) })
        add(listOf(item, 'children'), depth + 1)
      }
    }
    add(listOf(await read('bookmark.list'), 'bookmarks'), 0)
    return choices
  },
})

const LINK: Choose = {
  none: 'noLinks',
  load: async (read, _at, { t }) =>
    listOf(await read('link.list'), 'links').map((link) => {
      const { page, index, frame: _frame, ...now } = link
      return { label: t('whatOnPage', { page: String(page), what: now.url ? short(now.url) : now.toPage ? t('linkToPage', { page: String(now.toPage) }) : t('linkToOther') }), params: { page, index }, now }
    }),
}

const ADDED: Choose = {
  none: 'noAdded',
  load: async (read, _at, { t, p }) =>
    listOf(await read('content.list'), 'items').map((item) => {
      const { page, index, frame: _frame, ...now } = item
      return { label: t('whatOnPage', { page: String(page), what: now.text ? short(now.text) : `${p('Image')} ${sizeOf(item)}` }), params: { page, index }, now }
    }),
}

const IMAGE: Choose = {
  none: 'noImages',
  load: async (read, { page }, { p }) =>
    listOf(await read('page.listImages', { page }), 'images').map((item) => {
      const { image, rotation, flipH, flipV } = item
      return { label: `${p('Image')} ${image} (${sizeOf(item)})`, params: { page, image }, now: { rotation, flipH, flipV } }
    }),
}

const FIELD: Choose = {
  none: 'noFields',
  load: async (read, _at, { t }) =>
    listOf(await read('form.listFields'), 'fields').map((field) => {
      const { name, label, page } = field
      const what = label && label !== name ? `${short(label)} (${name})` : String(name)
      return { label: page ? t('whatOnPage', { page: String(page), what }) : what, params: { field: name }, now: field }
    }),
}

const PARAGRAPH: Choose = {
  none: 'noText',
  load: async (read, { page }) =>
    listOf(await read('text.listParagraphs', { page }), 'paragraphs').map(({ paragraph, text, fontSize }) => ({ label: short(text), params: { page, paragraph }, now: { text, fontSize } })),
}

const FIGURE: Choose = {
  none: 'noFigures',
  load: async (read, _at, { t, p }) =>
    listOf(await read('accessibility.listFigures'), 'figures').map(({ figure, page, alt }, i) => {
      const what = `${p('Figure')} ${i + 1}${alt ? `: ${short(alt)}` : ''}`
      return { label: page ? t('whatOnPage', { page: String(page), what }) : what, params: { figure }, now: alt ? { alt } : {} }
    }),
}

const HIDDEN_INFO: Choose = {
  none: 'hiddenNone',
  several: true,
  load: async (read, _at, { p }) =>
    listOf(await read('file.getHiddenInfo'), 'categories')
      .filter(({ count }) => Number(count) > 0)
      .map(({ category, label, count }) => ({ label: `${p(String(label))} (${count})`, params: { categories: category } })),
}

/** `today` written by one of the patterns Fill & Sign takes, for the list of them. */
const dated = (pattern: string, today: Date) => {
  const pad = (value: number, count: number) => String(value).padStart(count, '0')
  const name = (options: Intl.DateTimeFormatOptions) => new Intl.DateTimeFormat('en-US', options).format(today)
  return pattern.replace(/yyyy|yy|m+|d+/g, (code) => {
    switch (code) {
      case 'yyyy': return String(today.getFullYear())
      case 'yy': return pad(today.getFullYear() % 100, 2)
      case 'mmmm': return name({ month: 'long' })
      case 'mmm': return name({ month: 'short' })
      case 'dddd': return name({ weekday: 'long' })
      case 'ddd': return name({ weekday: 'short' })
      default: return pad(code[0] === 'm' ? today.getMonth() + 1 : today.getDate(), code.length)
    }
  })
}

const DATE: Record<'format' | 'language', Choose> = {
  format: {
    none: 'nothingToChoose',
    load: async (read) => {
      const { presets = [], format } = (await read('fillSign.setDateFormat')) as { presets?: string[]; format?: string }
      return [...new Set([...(format ? [format] : []), ...presets])].map((pattern) => ({ label: dated(pattern, new Date()), params: { format: pattern } }))
    },
  },
  language: {
    none: 'nothingToChoose',
    load: async (read, _at, { p }) => {
      const { languages = [] } = (await read('fillSign.setDateFormat')) as { languages?: { code: string; name: string }[] }
      return [{ label: p('Automatic'), params: { language: 'auto' } }, ...languages.map(({ code, name }) => ({ label: name, params: { language: code } }))]
    },
    first: async (read) => {
      const { language } = (await read('fillSign.setDateFormat')) as { language?: string }
      return ({ params }) => params.language === (language ?? 'auto')
    },
  },
}

const is = (key: string, ...values: string[]) => (typed: Typed) => values.includes(typed[key] ?? '')
const given = (key: string) => (typed: Typed) => (typed[key] ?? '') !== ''

/** The names of a command's own on/off and places; the rest are in `PARAM_LABELS`. */
const EXISTING = { replace: 'Replace the existing one' }

const COMMENT_PLACE = ['kind', 'page', 'at', 'body', 'frame', 'points', 'quads', 'from', 'to', 'knee', 'endings', 'strokes', 'stamp', 'dynamic', 'icon', 'find', 'all', 'color', 'fill', 'opacity', 'width', 'fontSize']
const TEXT_LOOK = ['fontFamily', 'fontSize', 'bold', 'italic', 'color', 'align'] as const
const LINK_LOOK = ['border', 'color', 'width', 'highlight'] as const
const ONLY_TEXT = Object.fromEntries(['text', ...TEXT_LOOK].map((key) => [key, is('kind', 'text')]))
const ONLY_IMAGE = Object.fromEntries(['rotation', 'flipH', 'flipV'].map((key) => [key, is('kind', 'image')]))

/** The forms, by command. A command without one and without a value to give runs at once. */
export const FORMS: Readonly<Record<string, CommandForm>> = {
  'comment.add': { fields: COMMENT_PLACE },
  'comment.edit': { fields: ['body', 'color', 'fill', 'opacity', 'width'] },
  'comment.reply': { fields: ['body'] },
  'comment.setReviewState': { fields: ['reviewState'] },

  'page.rotate': { fields: ['degrees', 'pages', 'subset', 'orientation'], names: { subset: 'Even and Odd Pages' }, choices: { subset: { all: 'All pages', odd: 'Odd pages', even: 'Even pages' }, orientation: { all: 'All pages', landscape: 'Landscape pages', portrait: 'Portrait pages' } } },
  'page.delete': { fields: ['pages'] },
  'page.duplicate': { fields: ['pages'] },
  'page.move': { fields: ['pages', 'to'] },
  'page.insertBlank': { fields: ['at', 'width', 'height'], names: { at: 'As page', width: 'Width', height: 'Height' } },
  'page.number': { fields: ['from', 'to', 'style', 'prefix', 'start'], start: { style: 'decimal' }, choices: { style: { none: 'Prefix only', decimal: '1, 2, 3', upperRoman: 'I, II, III', lowerRoman: 'i, ii, iii', upperAlpha: 'A, B, C', lowerAlpha: 'a, b, c' } } },
  'page.addText': { fields: ['text', 'page', 'at', 'width', ...TEXT_LOOK], names: { width: 'Width' } },
  'page.setBox': { fields: ['margins', 'pageBox', 'pages'], asks: true, needs: ['margins'], start: { margins: { left: 36, top: 36, right: 36, bottom: 36 }, pageBox: 'crop' }, names: { margins: 'Cut off' }, choices: { pageBox: { crop: 'Crop box', trim: 'Trim box', bleed: 'Bleed box', art: 'Art box', media: 'Media box' } } },

  'bookmark.add': { fields: ['title', 'page', 'parent', 'position'], choose: { parent: bookmarks('parent') }, names: { parent: 'Under the bookmark', position: 'Place in the list' } },
  'bookmark.rename': { fields: ['path', 'title'], choose: { path: bookmarks('path') }, changes: true },
  'bookmark.delete': { fields: ['path'], choose: { path: bookmarks('path') } },
  'bookmark.move': { fields: ['path', 'parent', 'position'], choose: { path: bookmarks('path'), parent: bookmarks('parent') }, names: { parent: 'Under the bookmark', position: 'Place in the list' } },
  'bookmark.setPage': { fields: ['path', 'page'], choose: { path: bookmarks('path') }, changes: true },

  'link.add': { fields: ['frame', 'page', 'url', 'toPage', ...LINK_LOOK], oneOf: ['url', 'toPage'] },
  'link.edit': { fields: ['link', 'url', 'toPage', ...LINK_LOOK], choose: { link: LINK }, changes: true },
  'link.delete': { fields: ['link'], choose: { link: LINK } },
  'content.set': { fields: ['added', 'text', ...TEXT_LOOK, 'rotation', 'flipH', 'flipV'], choose: { added: ADDED }, changes: true, when: { ...ONLY_TEXT, ...ONLY_IMAGE } },
  'content.delete': { fields: ['added'], choose: { added: ADDED } },
  'image.edit': { fields: ['image', 'rotation', 'flipH', 'flipV'], choose: { image: IMAGE }, changes: true },
  'image.delete': { fields: ['image'], choose: { image: IMAGE } },
  'text.edit': { fields: ['paragraph', 'text', 'fontFamily', 'fontSize', 'bold', 'italic', 'underline', 'color', 'align'], choose: { paragraph: PARAGRAPH }, changes: true },

  'form.addField': {
    fields: ['kind', 'page', 'frame', 'name', 'group', 'export', 'caption', 'options', 'editable', 'multiSelect', 'multiline'],
    names: { export: 'Value when chosen', caption: 'Text on the button', editable: 'Allow user to enter custom text', multiSelect: 'Multiple selection' },
    when: { name: (typed) => typed.kind !== 'radio', group: is('kind', 'radio'), export: is('kind', 'radio'), caption: is('kind', 'button'), options: is('kind', 'comboBox', 'listBox'), editable: is('kind', 'comboBox'), multiSelect: is('kind', 'listBox'), multiline: is('kind', 'text') },
  },
  'form.setProps': {
    fields: ['field', 'label', 'name', 'required', 'readOnly', 'default', 'options', 'multiline', 'maxLength', 'align', 'fontSize', 'checkStyle', 'rotation', 'locked'],
    asks: true,
    changes: true,
    choose: { field: FIELD },
    names: { default: 'Default value', label: 'Tooltip' },
    when: {
      options: is('kind', 'comboBox', 'listBox'),
      multiline: is('kind', 'text'),
      maxLength: is('kind', 'text'),
      default: is('kind', 'text', 'date', 'comboBox', 'listBox'),
      align: is('kind', 'text', 'date', 'comboBox', 'listBox'),
      fontSize: is('kind', 'text', 'date', 'comboBox', 'listBox', 'button'),
      checkStyle: is('kind', 'checkbox', 'radio'),
    },
  },
  'form.deleteField': { fields: ['field'], choose: { field: FIELD } },
  'form.setTabOrder': {
    fields: ['order', 'pages'],
    asks: true,
    needs: ['order'],
    everyPage: true,
    start: { order: 'row' },
    choices: { order: { row: 'Tab order: by rows', column: 'Tab order: by columns', structure: 'Tab order: by document structure', annotations: 'Tab order: as the fields were added' } },
  },
  'fillSign.add': { fields: ['kind', 'page', 'at', 'text'], when: { text: is('kind', 'text', 'signature', 'initials') } },
  'fillSign.setDateFormat': { fields: ['format', 'language'], asks: true, choose: DATE },

  'file.protect': {
    fields: ['openPassword', 'permissionsPassword', 'printing', 'changes', 'copy', 'accessibility'],
    asks: true,
    oneOf: ['openPassword', 'permissionsPassword'],
    secret: ['openPassword', 'permissionsPassword'],
    note: 'protectNote',
    start: { printing: 'high', changes: 'none', accessibility: true },
    when: Object.fromEntries(['printing', 'changes', 'copy', 'accessibility'].map((key) => [key, given('permissionsPassword')])),
    names: { openPassword: 'Password to open the document', permissionsPassword: 'Password to change these limits', printing: 'Printing allowed', changes: 'Changes allowed', copy: 'Content copying', accessibility: 'Content copying for accessibility' },
    choices: {
      printing: { none: 'None', low: 'Low Resolution (150 dpi)', high: 'High Resolution' },
      changes: { none: 'None', pages: 'Inserting, deleting, and rotating pages', fillSign: 'Filling in form fields and signing existing signature fields', commentFillSign: 'Commenting, filling in form fields, and signing existing signature fields', anyExceptExtract: 'Any except extracting pages' },
    },
  },
  'file.removeHidden': { fields: ['hiddenInfo'], asks: true, choose: { hiddenInfo: HIDDEN_INFO }, note: 'removeHiddenNote' },
  'file.setHeaderFooter': {
    fields: ['headerLeft', 'headerCenter', 'headerRight', 'footerLeft', 'footerCenter', 'footerRight', 'pages', 'startNumber', 'fontSize', 'color', 'margins', 'replace'],
    asks: true,
    everyPage: true,
    oneOf: ['headerLeft', 'headerCenter', 'headerRight', 'footerLeft', 'footerCenter', 'footerRight'],
    note: 'headerFooterNote',
    names: { headerLeft: 'Left Header Text', headerCenter: 'Center Header Text', headerRight: 'Right Header Text', footerLeft: 'Left Footer Text', footerCenter: 'Center Footer Text', footerRight: 'Right Footer Text', ...EXISTING },
  },
  'file.setWatermark': {
    fields: ['text', 'pages', 'color', 'opacity', 'rotation', 'fontSize', 'behind', 'replace'],
    asks: true,
    needs: ['text'],
    everyPage: true,
    start: { opacity: 0.5, rotation: -45, color: { rgb: '#808080' } },
    names: { behind: 'Appear behind page', ...EXISTING },
  },
  'file.setBackground': { fields: ['color', 'opacity', 'pages', 'replace'], asks: true, needs: ['color'], everyPage: true, start: { color: { rgb: '#FFF8E1' } }, names: EXISTING },
  'file.removeMarks': { fields: ['kind', 'pages'], everyPage: true, choices: { kind: { headerFooter: 'Header and footer', watermark: 'Watermark', background: 'Background' } } },
  'file.flatten': { fields: ['comments', 'fields'], asks: true, start: { comments: 'flatten', fields: 'flatten' }, note: 'flattenNote', names: { comments: 'Comments', fields: 'Form fields' }, choices: { comments: { flatten: 'Make part of the page', keep: 'Leave as they are' }, fields: { flatten: 'Make part of the page', keep: 'Leave as they are' } } },
  'file.setInitialView': {
    fields: ['navigation', 'layout', 'magnification', 'page', 'displayTitle', 'language', 'binding', 'fitWindow', 'centerWindow', 'fullScreen', 'hideMenubar', 'hideToolbar', 'hideWindowUi'],
    asks: true,
    changes: true,
    present: async (read) => ((await read('file.setInitialView')) as { initialView?: Record<string, unknown> }).initialView ?? {},
    names: {
      navigation: 'Navigation tab', layout: 'Page layout', magnification: 'Magnification', page: 'Open to page', displayTitle: 'Show the title, not the file name', binding: 'Binding',
      fitWindow: 'Resize window to initial page', centerWindow: 'Center window on screen', fullScreen: 'Open in Full Screen mode', hideMenubar: 'Hide menu bar', hideToolbar: 'Hide toolbars', hideWindowUi: 'Hide window controls',
    },
    choices: {
      navigation: { page: 'Page Only', bookmarks: 'Bookmarks Panel and Page', pages: 'Pages Panel and Page', attachments: 'Attachments Panel and Page', layers: 'Layers Panel and Page' },
      layout: { default: 'Default', single: 'Single Page', continuous: 'Single Page Continuous', twoUp: 'Two-Up (Facing)', twoUpContinuous: 'Two-Up Continuous (Facing)', twoUpCover: 'Two-Up (Cover Page)', twoUpContinuousCover: 'Two-Up Continuous (Cover Page)' },
      magnification: { default: 'Default', actual: 'Actual Size', fitPage: 'Fit Page', fitWidth: 'Fit Width', fitHeight: 'Fit Height', fitVisible: 'Fit Visible' },
      binding: { left: 'Left Edge', right: 'Right Edge' },
    },
  },

  'measure.distance': { fields: ['points', 'page', 'label'] },
  'measure.perimeter': { fields: ['points', 'page', 'label'] },
  'measure.area': { fields: ['points', 'page', 'label'] },
  'measure.setScale': { fields: ['points', 'page', 'distance', 'unit', 'precision', 'name'], needs: ['points', 'distance', 'unit'], start: { unit: 'm' }, note: 'scaleNote', names: { points: 'Two points', distance: 'Real distance between them', precision: 'Decimals' } },

  'accessibility.fix': { fields: ['rule', 'value'], names: { value: 'Title or language' }, when: { value: (typed) => typed.rule !== 'tabOrder' }, choices: { rule: { primaryLanguage: 'Primary language', title: 'Title', tabOrder: 'Tab order' } } },
  'accessibility.setAlt': { fields: ['figure', 'alt', 'decorative'], choose: { figure: FIGURE }, names: { decorative: 'Decorative figure' }, when: { alt: (typed) => typed.decorative !== 'true' } },
  'pdfa.convert': { fields: ['level'], asks: true, start: { level: '2b' }, note: 'pdfaNote', choices: { level: { '2b': 'PDF/A-2b', '3b': 'PDF/A-3b' } } },
}

/** Whether `command` asks a person for values before it runs, `given` those it is run with. */
export const asksFirst = (command: string, params: Record<string, unknown> | undefined): boolean => !!FORMS[command]?.asks && !(params && Object.keys(params).length)
