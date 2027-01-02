# Fonts bundled in the PDF export

- Lato (Regular, Bold, Italic, Bold Italic), SIL Open Font License 1.1: `crates/notecraft-core/fonts/OFL-Lato.txt`
- Inconsolata, SIL Open Font License 1.1: `crates/notecraft-core/fonts/OFL-Inconsolata.txt`

They are embedded (subsetted) in the PDF files NøteCraft produces. Emoji and other alphabets come
from the fonts installed with macOS; right to left scripts are not laid out.

## Fonts bundled in the Windows application

- Noto Emoji (monochrome), SIL Open Font License 1.1, and the emoji icon font (MIT), both shipped with egui (`epaint_default_fonts`).
