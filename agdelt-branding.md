# Agdelt — Brand and Icon Brief

Silver tablet. Scratch a line. Gone.

## 0. What this document is for

Decisions, not atmosphere. Every line below either fixes a value, forbids
something, or states a rule a designer can be held to. If a section can be
deleted without changing a pixel, delete it.

## 1. Vibes

### Core image: a dark, moonlit night, nothingness

`agdelt` is a tool for the moment before a thought is lost. The branding should feel like that moment: quiet, fast, and slightly luminous. A dark, moonlit night is the right canvas—not because the tool is gloomy, but because it is *unobtrusive*. It sits in the background until you need it, then appears, takes your note, and vanishes. The moon is the light you write by when everything else is dark.

### Core image: Selene, the moon, and silver

Selene is the Greek personification of the moon, sister of Helios and Eos, daughter of the Titans Hyperion and Theia. She drives a chariot across the night sky, often described as **silvery** in later poetic tradition—Nonnos places her in a "silver car." She is associated with a crescent on her brow, a veil, and a torch. She is not a warrior goddess or a goddess of wisdom; she is the quiet, persistent light that makes the night navigable.

For `agdelt`, Selene is the *tone*: nocturnal, silver, calm. The name itself derives from Greek *selas* (brightness), which is a nice accident for a tool that is meant to make a fleeting thought briefly bright and then release it.



## 2. The two metaphors, and which one owns what

There are two ideas in the name and they pull opposite ways. Night is slow and
ambient. Quicksilver is fast and restless. Do not let them compete.

- **Night is the ground.** It never moves. It is why the tool can sit on a
  desktop without being seen.
- **Quicksilver is the state change.** It appears only on interaction — cursor,
  active field, save confirmation. It is the only thing that moves.
- **Silver is the material.** Tablet, moon, mercury. One word, three objects,
  all the same metal.

Never write a paragraph explaining the moon. Show a crescent or don't.

## 3. Etymology, corrected

- **δέλτος, ἡ** — writing tablet, wax on wood. LSJ derives the word from the
  letter **Δ**, from the old triangular shape of tablets. Extended in Attic and
  Koine to any writing: letter, will, document. Aeschylus: *δέλτοις φρενῶν*,
  the tablets of the heart. Medieval neuter: a book.
- **Ag** — Latin *argentum*, the chemical symbol. Not a root. Greek for silver
  is ἄργυρος, so a genuine Greek compound would be *argyrodeltos*. The name is
  a hybrid and that is fine; stop dressing it as Greco-Latin.
- **quicksilver** — *quick* as in living, a loan-translation of *argentum
  vivum*.

The delta derivation is the useful part. It hands the mark its geometry.

## 4. Palette

Roles, not moods. Nothing outside this table ships.

| token      | hex       | use |
|------------|-----------|-----|
| ground     | `#0B1020` | app background, icon bed |
| surface    | `#111A2E` | raised panels, wax recess |
| ink        | `#E8ECF4` | primary text, icon fill |
| lunar      | `#9AA6BD` | secondary text, inactive icon |
| quicksilver| `#CFE0F5` | cursor, active state, focus ring only |
| gold       | `#B8912F` | one thing: the saved tick. Nothing else. |

Quicksilver is for state. Gold is for completion. Do not swap them.

## 5. Grid and weight

Draw every size separately. Never scale down — a scaled 128 is not a 16.

| grid | live area | stroke | corner r | min gap |
|------|-----------|--------|----------|---------|
| 16   | 14×14     | 1.5    | 1        | 1.5     |
| 24   | 20×20     | 2      | 1.5      | 2       |
| 32   | 26×26     | 2.5    | 2        | 2.5     |
| 48   | 40×40     | 3      | 3        | 3       |
| 128  | 104×104   | 8      | 8        | 8       |

Snap all terminals to the pixel grid at 16 and 24. Negative space ≥ stroke
weight. No feature smaller than 1px at 16. Single colour must work: every mark
renders in `ink` on `ground`, and in 1-bit, with no loss.

## 6. Construction

Four recipes, in priority order. All derive from Δ.

**A. Delta tablet (primary).** Outer contour is a triangle with a flat-clipped
apex and rounded base corners. Inner recess inset 2.5u. Three horizontal
scratch strokes inside, lengths descending, left-aligned. Reads as Δ, as a
tablet, and as text. On 16: apex `(8,2)` clipped 2u wide, base `(2.5,13.5)` to
`(13.5,13.5)`, r1.5, recess inset 2.5, scratches at y 7.5/9.5/11.5, lengths
4/5/3.5.

**B. Crescent recess.** Recipe A, with the recess struck through by a crescent
notch on the left edge. Use when A alone reads too much like a warning icon.

**C. Scratch and drop.** No tablet. One quicksilver droplet whose tail
flattens into a horizontal stroke, entering from the right. The stroke is the
cursor, the drop is the metal. Fastest to read at 16; least distinctive.

**D. Bare scratch.** Three descending strokes inside a delta outline, nothing
else. The most reduced. Only for 24 and up.

Forbidden: goddesses, faces, chariots, horses, torches, stars, craters,
gradients, drop shadows, more than two shapes, any moon that is a full disc.

## 7. States

`idle` lunar · `hover` ink · `active/typing` quicksilver, plus a 1u
quicksilver ring · `saved` gold tick, 400ms, then back to ink · `error` ink at
60% with the apex broken.

## 8. Wordmark

Lowercase `agdelt`, bundled monospace, tracking `-0.01em`, no space before the
icon. Lockup is horizontal above 24. Below 24, icon only. Never set the name
in a second typeface, never capitalise the A, never italicise.

## 9. Voice

Terse, dry, nocturnal. No exclamation marks. No "supercharge your workflow."
Verbs before adjectives. The register is the README line and nothing louder.
Nouns are concrete: tablet, scratch, line, gone.

## 10. The line

**A silver tablet for the moonlit thought. Captured at quicksilver speed, then
gone.**

## 11. Prompt block (for generating candidates)

> Flat vector icon, single colour `#E8ECF4` on `#0B1020`, no gradient, no
> shadow. A writing tablet whose outer silhouette is a shallow triangle with a
> flat-clipped apex and rounded base corners; a wax recess inset from the edge;
> three short horizontal scratch strokes inside, descending in length, left
> aligned. Geometric, monospace-adjacent, 2px optical stroke on a 24 grid,
> pixel-snapped. Must read at 16px. No moon, no face, no ornament.

## 12. Don't

Don't add a crescent to A as decoration — B is a variant, not a garnish.
Don't draw the mercury as a droplet with a highlight. Don't use gold for
anything but the saved tick. Don't write more brand prose than this page.