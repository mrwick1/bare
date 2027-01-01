# A retained style after a frame ended the page

A `style` that has a shorthand with `var()` and a longhand of it (`padding: var(--a); padding-top: 1px`) has no exact text. The document keeps it as an input of its own rules (`RuleSet::set_inline_inputs`). The code changed the rules in place with `Rc::get_mut`. But the font loader keeps a weak link to the rules that it read last (`fonts_link.rs`), and `Rc::get_mut` refuses an `Rc` that has a weak link. So the second such write after a frame ended with the panic `rules of a document with retained inputs are its own`. resend.com ended this way at its first snapshot.

Now the document first compares the inputs. Equal inputs change nothing. Other inputs move the rules to a new `Rc`, so the font loader sees that they are new rules.

The test `a_second_retained_style_after_a_frame_keeps_the_page` failed with the same panic before the fix.

Cost rows (`cssom_load`, `style_load`, `refresh_load`, `sheets_load`): 22 rows, mean +0.001% under glibc, none over the rule.

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Both sides were built on the same machine.
