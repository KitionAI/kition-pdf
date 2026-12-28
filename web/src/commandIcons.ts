/**
 * Tessera icons for the PDF engine's commands that @kition/base/editor's rules cannot read (they draw
 * the neutral command mark otherwise): its own vocabulary, by command id. Registered once, when the
 * editor loads (`main.tsx`); ribbons and menus built from engine commands draw them.
 */
import { TesseraIcons, registerCommandIcons } from '@kition/base/editor'


registerCommandIcons({
  "accessibility.fix": TesseraIcons.AccessibilityIcon,
  "file.compare": TesseraIcons.GitCompareIcon,
  "measure.setScale": TesseraIcons.RulerIcon,
  "ocr.status": TesseraIcons.ScanTextIcon,
  "redaction.mark": TesseraIcons.EyeOffIcon,
})
