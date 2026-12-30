# Test fonts

Subsets of OFL fonts for the shaper tests. Each subset keeps ASCII, Latin-1, Latin Extended-A, common punctuation and the `fi` and `fl` ligatures, with all layout tables and variation tables. Inter also keeps Cyrillic (U+0410 to U+044F) to test words outside the table path.

| File | Source | Licence |
| --- | --- | --- |
| `Inter-var-subset.ttf` | Inter (variable, `opsz` and `wght`), google/fonts `ofl/inter` | SIL OFL 1.1. Copyright 2016 The Inter Project Authors |
| `Lato-Regular-subset.ttf` | Lato Regular (static), google/fonts `ofl/lato` | SIL OFL 1.1. Copyright 2011-2015 tyPoland Lukasz Dziedzic, Reserved Font Name "Lato" |
| `Roboto-Regular-subset.ttf` | Roboto (variable, `wght` and `wdth`), google/fonts `ofl/roboto` | SIL OFL 1.1. Copyright 2011 The Roboto Project Authors |
| `FiraCode-var-subset.ttf` | Fira Code (variable, `wght`), google/fonts `ofl/firacode` | SIL OFL 1.1. Copyright 2014-2020 The Fira Code Project Authors |
| `NotoSansJP-Regular-subset.ttf` | Noto Sans JP Regular (static), notofonts/noto-cjk `Sans/SubsetOTF/JP` | SIL OFL 1.1. Copyright 2014-2021 Adobe |

Made with `python3 -m fontTools.subset <font> --unicodes=<set> --layout-features='*' --no-hinting --notdef-outline`.
The OFL 1.1 text is in `data/fonts/OFL.txt`. Each font file keeps its own copyright and licence strings in the `name` table. To verify: the exact licence file of each upstream font.
The Noto subset has kana, the kana marks, common CJK punctuation, 70 ideographs, 17 Hangul syllables and a few Latin letters, to test the text of `face_wide.rs`.
