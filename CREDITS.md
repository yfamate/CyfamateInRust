# Cyfamate credits

State 2026-11-17. Forms marked "after" = written anew; no code copied unless named "port".

## Base

| part | origin | licence |
|---|---|---|
| engine base | YaneuraOu V9.80 (d47c9bf), yaneurao, https://github.com/yaneurao/YaneuraOu | GPL-3.0 |
| search, move ordering, histories, TT, time management, threads, NNUE structure | Stockfish developers (through YaneuraOu), https://github.com/official-stockfish/Stockfish | GPL-3.0 |
| names in inherited YaneuraOu code | Apery, Bonanza, Ponanza, elmo, Qugiy (WCSC31 appeal), NineDayFever, MurmurHash64A (Austin Appleby), incbin, lichess stockfish.wasm, Stockfish WDL_model, Stockfish Finny tables | via YaneuraOu |
| df-pn mate routine | YaneuraOu mate/mate_dfpn.hpp | GPL-3.0 |
| pawn-drop file mask, one-sentinel form (pawn_drop_mask) | KazApps, YaneuraOu fork branch perf/pawn-drop-mask d496a1af90 (2026-11-27), https://github.com/KazApps/YaneuraOu; method Qugiy (WCSC31 appeal) | GPL-3.0 |

## Stockfish commits ported

| form | commit | author | date |
|---|---|---|---|
| quiet scoring: pawn-history row once | PR #7159 | felix314159 | 2026-09-11 |
| quiet scoring: sum in a local | PR #7115 | mstembera | 2026-09-01 |
| continuation-correction prefetch | 4150d22b86 | Bartosz Paprzycki | 2026-08-10 |
| shared correction-history prefetch in do_move | 1a67ccc72e | anematode | 2025-12-23 |
| move sorting on AVX512ICL | 04ce2c04d7 | Timothy Herchen | 2026-05-04 |
| static-eval null-move reduction term | 356d7c5c12; 0c5892a95e | Shawn Xu; AliceRoselia | 2026-07-26; 2026-09-09 |
| search terms | 7bd32a51f5, 2be0b2cdb4, b1053e60b7 | FauziAkram | 2026-05 |
| LMR divisor by depth | ce330df8be | FauziAkram | 2026-09-18 |
| search terms | 319d61effd | Dubslow | 2026-05-19 |
| search terms | 645b636dfa, 5ca4bfe72b, 7a372f3fd7 | Stefan Geschwentner | 2026-06 .. 09 |
| search terms | d64835051e, 9c11e2317a | Michael Chaly | 2026-06-25; 2026-09-18 |
| search terms | 218c74ec4d | mstembera | 2026-08-01 |
| thread vote | 9449162d58 | Robert Nurnberg | 2026-07-03 |
| null-move reduction on odd threads | 61c6871785 | Zero22-Cap | 2026-10-28 |
| 1 GiB TT pages | be9df38f27 | anematode | 2026-05-24 |
| dynamic futility depth cutoff | fa8b6add9d | Guy Vreuls | 2026-08-10 |
| large allocations by mmap; MAP_FAILED | 7ab49b9bda; 5cae0fab7d | Joost VandeVondele | 2026-08-25; 2026-08-29 |
| LMR extension limit | 1548538ede | Joost VandeVondele | 2026-09-18 |
| step order (read at def601cc15) | with YaneuraOu 9823f0d018, 7b6eec7cdf | yaneurao | 2026-11-12 |
| upcoming-repetition cuckoo tables | Stockfish form | method: Marcel van Kervinck | - |

Search terms selected via the YaneuraOu Stockfish search audit by yaneurao (77a20e5141, 7d9743646f, e2a0e6fd22).

## Other chess engines (after; no code copied)

| engine | form | origin | author |
|---|---|---|---|
| Caissa | material correction history (hand correction) | 403c8ad4 (2023-10-26) | Michał Witanowski |
| Caissa | corrected eval re-read | ac9cfea488 (2026-11-10) | Michał Witanowski |
| Sirius | major-piece correction history | 3099cdef (2024-09-08) | mcthouacbb |
| Sirius | continuation correction plies 3 .. 7; RFP history divisor | read at 0aab371e4d | mcthouacbb |
| Berserk; Ethereal | threat-indexed butterfly history | PR #304, c6881cd985 (2021-12-09); 341c43f0bf (2022-05-21) | Jay Honnold; Andrew Grant |
| Triumviratus 8.0 / 8.1 | phase-keyed margins; LMR gap; surprise time rule | TmSurpriseScale, LmrGapMul | Francesco Torsello |
| Reckless | qsearch and search terms | read at aec5cb2e80 | codedeliveryservice |
| Reckless | tt-move distrust | f8b4023f10 (2026-04-11) | 87flowers |
| Reckless | LMR term by critical chain length | PR #1124, 3de397316b (2026-08-24) | cj5716 |
| Stormphrax | search terms | read at d1468d99e3 | Ciekce |
| Stormphrax | low-depth singular extension | PR #221, 31c670db76 (2025-04-02) | Ciekce |
| Viridithas; PlentyChess; Obsidian | search terms | read at d82194945e; fdbdbccab8; 720614a61e | cosmobobak; Yoshie2000; gab8192 |
| integral | singular margin by tt-move history | PR #252, c20a2ce92b (2026-09-18) | Aron Petkovski |
| Bread-Engine | reduction history | read at 65b5ff700f | Nonlinear2 |
| Leela Chess Zero | NN result cache | NNCache | lc0 developers |

## Shogi engines, tools

| origin | use | licence |
|---|---|---|
| Stoat | TT-beta cut | PR #140, 01519f1a45 (2025-08-28) | 87flowers |
| Stoat | complexity-scaled correction bonus | PR #160, 509a7c3885; PR #114, 693934cd4b | KazApps; xu-shawn |
| Stoat | key-difference continuation correction | PRs #212, #213 (2026-07) | KazApps |
| Stoat | drop LMR; losing-node quiet skip | read at a20cb5f95f | - |
| Stoat | prior art: hand and major-piece correction keys | PR #154, 6544cb7967; PR #155, 278bd92f22 | 87flowers |
| tatara, SH11235 (#306 30bdfe525a, #311 b704ba8e9a) | threat feature tables; NNUE trainer | MIT (notice below) |
| rshogi, SH11235 | net format; FT transform fused into first layer (PR #1147, 322e256044, 2026-09-29) | GPL-3.0 |
| rshogi/attic, SH11235 | after: scalar-reference tests of the SIMD eval path; no code copied | - |
| threat-input chess lineage | Monty #87, #114, #116 (Viren6); Yukari 2d482c64; PlentyChess #400, #411 (Yoshie2000); Stockfish 8e5392d79a (sscg13, Shawn Xu; Carlos Esparza); 87flowers | - |
| NAGISA_V4, keinoda (keinoda/YaneuraOu, tag nagisa-v4, 2026-10-30) | search constants | GPL-3.0 |
| Suisho-BM, tayayan (read at 401452eb82) | proof retention after KeepOnlyProofs | GPL-3.0 |
| KomoringHeights, komori-n | delayed expansion of interposed drops | GPL-3.0 |
| dlshogi, cshogi; Tadao Yamaoka | DL model input / output contract; tools | GPL-3.0 |
| tanuki-, nodchip (PRs #4, #5, #6 by KazApps; 0fb73c66, d3fd00ba, 3766d902) | search patches | GPL-3.0 |

## Papers, algorithms

- df-pn: A. Nagai, "Df-pn Algorithm for Searching AND/OR Trees and Its Applications", PhD thesis, University of Tokyo, 2002.
- proof, disproof pieces: M. Seo (脊尾昌宏), Game Programming Workshop 1999.
- GHI: A. Kishimoto, M. Müller, "A General Solution to the Graph History Interaction Problem", AAAI 2004.
- 1+ε threshold: J. Pawlewicz, Ł. Lew, "Improving Depth-First PN-Search: 1 + ε Trick", Computers and Games 2006.
- parallel df-pn: T. Kaneko, "Parallel Depth First Proof Number Search", AAAI 2010.
- division by constant: D. Lemire, O. Kaser, N. Kurz, "Faster Remainder by Direct Computation", Software: Practice and Experience, 2019.
- xorshift: G. Marsaglia, "Xorshift RNGs", Journal of Statistical Software, 2003. splitmix64: Sebastiano Vigna (public domain).

## Teacher data

DL水匠 positions; floodgate game records (CSA); kif .pack archives.

## Notice: tatara

```text
MIT License

Copyright (c) 2026 SH11235

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```
