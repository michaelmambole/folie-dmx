// Mise en page du manuel de Folie-DMX. Le corps (corps.typ) est produit par pandoc à
// partir des chapitres Markdown : voir scripts/manuel.sh.

#let version = sys.inputs.at("version", default: "")
#let date = sys.inputs.at("date", default: "")

#let encre = rgb("#1d1f24")
#let gris = rgb("#6b7079")
#let filet = rgb("#d9dce1")
#let ambre = rgb("#f2a93b")
#let rouge = rgb("#e5484d")
#let fond-code = rgb("#f3f4f6")

#set document(title: "Folie-DMX : manuel utilisateur", author: "Folie-DMX")
#set text(font: "Inter", size: 10pt, lang: "fr", fill: encre, hyphenate: true)
#set par(justify: true, leading: 0.62em, spacing: 0.95em)
#show raw: set text(font: "JetBrains Mono", size: 8.6pt)
#show raw.where(block: false): it => box(fill: fond-code, inset: (x: 2.5pt), outset: (y: 2.5pt), radius: 2pt, it)
#show raw.where(block: true): it => block(fill: fond-code, inset: 8pt, radius: 3pt, width: 100%, it)
#show link: it => text(fill: rgb("#2f6fd0"), it)
#show strong: set text(weight: "medium")
#set list(indent: 0.6em, body-indent: 0.5em)
#set enum(indent: 0.6em, body-indent: 0.5em)

// Tableaux : en-tête discret, lignes séparées par un filet, coupables entre deux pages.
#set table(stroke: (x, y) => if y > 0 { (top: 0.5pt + filet) }, inset: (x: 5pt, y: 4.5pt))
#show table.cell.where(y: 0): set text(weight: "medium", fill: gris, size: 8.8pt)
#show table: set text(size: 9pt)
#show table: set par(justify: false)
#show figure.where(kind: table): set block(breakable: true)
#show figure.where(kind: table): it => align(left, if it.body.has("body") { it.body.body } else { it.body })

// Images : centrées, avec un cadre fin et leur légende dessous.
#show figure.where(kind: image): it => block(breakable: false, width: 100%, above: 1.2em, below: 1.4em)[
  #align(center, box(stroke: 0.5pt + filet, radius: 2pt, clip: true, it.body))
  #v(0.2em)
  #align(center, text(size: 8.5pt, fill: gris, it.caption.body))
]

// Encadrés (citations Markdown).
#show quote.where(block: true): it => block(
  fill: rgb("#fff6e6"), stroke: (left: 2.5pt + ambre), inset: (x: 10pt, y: 8pt), width: 100%, radius: 2pt, it.body,
)

// Titres : chaque chapitre commence sur une page impaire.
#set heading(numbering: (..n) => if n.pos().len() <= 2 { numbering("1.1", ..n) })
#show heading.where(level: 1): it => {
  pagebreak(weak: true, to: "odd")
  v(3.2cm)
  if it.numbering != none {
    text(size: 13pt, fill: rouge, weight: "medium")[Chapitre #counter(heading).display("1")]
    v(0.4em)
  }
  text(size: 26pt, weight: "medium", it.body)
  v(0.6em)
  line(length: 3cm, stroke: 2pt + ambre)
  v(1.4em)
}
#show heading.where(level: 2): it => block(above: 1.8em, below: 0.9em, breakable: false)[
  #text(size: 15pt, weight: "medium")[#counter(heading).display() #h(0.4em) #it.body]
]
#show heading.where(level: 3): it => block(above: 1.4em, below: 0.7em, text(size: 11.5pt, weight: "medium", it.body))
#show heading.where(level: 4): it => block(above: 1.2em, below: 0.6em, text(size: 10pt, weight: "medium", fill: gris, it.body))

// --- Couverture ----------------------------------------------------------------------
#set page(paper: "a4", margin: 0pt, fill: rgb("#121316"))
#place(top + left, dx: 2.4cm, dy: 3.2cm, image("captures/icone.png", width: 3.4cm))
#place(top + left, dx: 2.4cm, dy: 8.6cm, block(width: 15cm)[
  #text(size: 46pt, weight: "medium", fill: white)[Folie-DMX]
  #v(0.2em)
  #text(size: 20pt, fill: ambre)[Manuel utilisateur]
  #v(1.6em)
  #text(size: 11.5pt, fill: rgb("#b8bcc4"))[
    Console lumière libre pour Mac, Windows et Linux,\
    inspirée de la grandMA2.
  ]
])
#place(bottom + left, dx: 2.4cm, dy: -2.4cm, text(size: 10pt, fill: rgb("#8a8f98"))[
  #if version != "" [Version #version] #if date != "" [· #date] \
  Logiciel libre sous licence GNU GPL v3 · github.com/michaelmambole/folie-dmx
])
#pagebreak()

// --- Pages intérieures ---------------------------------------------------------------
#set page(
  fill: none,
  margin: (top: 2.2cm, bottom: 2.2cm, inside: 2.3cm, outside: 2cm),
  header: context {
    let n = here().page()
    let chapters = query(heading.where(level: 1).before(here()))
    if n > 2 and chapters.len() > 0 {
      set text(size: 8pt, fill: gris)
      let title = chapters.last().body
      if calc.even(n) [Folie-DMX #h(1fr) #title] else [#title #h(1fr) Manuel utilisateur]
      v(-0.5em)
      line(length: 100%, stroke: 0.4pt + filet)
    }
  },
  footer: context {
    let n = here().page()
    if n > 2 {
      set text(size: 8.5pt, fill: gris)
      if calc.even(n) [#counter(page).display()] else [#h(1fr) #counter(page).display()]
    }
  },
)
#counter(page).update(1)

// Page 2 : au verso de la couverture.
#v(1fr)
#text(size: 8.5pt, fill: gris)[
  Folie-DMX est un logiciel libre : vous pouvez le redistribuer et le modifier selon les
  termes de la licence GNU GPL, version 3 ou ultérieure. Il est fourni sans aucune
  garantie. Les captures d'écran de ce manuel sont produites automatiquement, avec un
  show de démonstration, à chaque version.
]
#pagebreak()

// Sommaire.
#[
  #set par(justify: false)
  #text(size: 26pt, weight: "medium")[Sommaire]
  #v(1.2em)
  #show outline.entry.where(level: 1): it => block(above: 1.1em, text(weight: "medium", it))
  #outline(title: none, depth: 2, indent: 1.4em)
]

#include "corps.typ"
