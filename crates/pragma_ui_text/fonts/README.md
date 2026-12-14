# Bundled font

`NotoSans-Regular-LatinCyrillic.ttf` is **Noto Sans Regular** (version 2.015) by the Noto Project
Authors, from <https://github.com/notofonts/latin-greek-cyrillic>, licensed under the
**SIL Open Font License 1.1** (`OFL.txt` next to it). Noto Sans declares no Reserved Font Name.

It is a subset made with `fonttools` (`pyftsubset`) to Basic Latin, Latin-1, Latin Extended-A/B,
Cyrillic (U+0400–U+04FF), general punctuation, `€`, `№`, `™`, arrows and `U+FFFD`, keeping the
`kern`, `liga`, `mark`, `mkmk`, `ccmp` and `locl` features and dropping hinting:

```text
pyftsubset NotoSans-Regular.ttf \
  --unicodes="U+0020-007E,U+00A0-024F,U+0400-04FF,U+2010-2027,U+2030-203A,U+20AC,U+2116,U+2122,U+2190-2193,U+2212,U+25B6,U+25BC,U+2713,U+FFFD" \
  --layout-features='kern,liga,mark,mkmk,ccmp,locl' --hinting=false \
  --output-file=NotoSans-Regular-LatinCyrillic.ttf
```

It is compiled into `pragma_ui_text` only with the `bundled-font` feature (on by default in the
`pragma_ui` facade, DECISIONS.md #60). The font stays under the OFL; the code of this repository
stays under MIT.
