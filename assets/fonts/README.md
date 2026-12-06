# Embedded fonts

libdock embeds two typefaces, subset to the characters and icons it uses so the
binary stays small.

| File | Source | License |
| --- | --- | --- |
| `Inter-Regular.ttf`, `Inter-SemiBold.ttf` | [Inter 4.1](https://github.com/rsms/inter) | SIL Open Font License 1.1 (`LICENSE-Inter.txt`) |
| `Phosphor.ttf` | [Phosphor Icons](https://github.com/phosphor-icons/web) (regular weight) | MIT (`LICENSE-Phosphor.txt`) |

## Regenerating the subsets

```sh
pip install fonttools brotli
U="U+0020-007E,U+00A0-017F,U+2010-2027,U+2190-2193,U+2212,U+2318,U+25CF,U+2713"
pyftsubset Inter-Regular.ttf  --unicodes="$U" --output-file=Inter-Regular.ttf  --layout-features='kern,liga,calt,tnum' --no-hinting --desubroutinize
pyftsubset Inter-SemiBold.ttf --unicodes="$U" --output-file=Inter-SemiBold.ttf --layout-features='kern,liga,calt,tnum' --no-hinting --desubroutinize
pyftsubset Phosphor.ttf --unicodes="<code points from src/gui/theme.rs, module icon>" --output-file=Phosphor.ttf --no-hinting --glyph-names
```

Every icon is a private-use code point listed in `src/gui/theme.rs`
(`mod icon`). To add an icon, look up its code point in Phosphor's
`style.css`, add the constant, and add the code point to the subset command.
