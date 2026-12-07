# SAT declaration PDFs: parser output model

`sat_parser::declarations::parse_declaration(bytes) -> Result<ParsedDeclaration, DeclarationError>` reads the PDFs `sat-crawler` downloads (see [`sat-crawler/docs/declarations.md`](../../sat-crawler/docs/declarations.md)): the declaration, its acuse de recibo, the "información registrada de pagos" record and the annual installment payment form. `sat-cli declarations parse <FILE|DIR> [--compact]` prints the same model as JSON. The crate is pure: no network, no async, nothing on disk.

Samples used while building the parser are private (they contain taxpayer data); the tests use synthetic positioned-text fixtures with invented values (`src/declarations/testdata/`).

## How a PDF is read

1. **Opening** (`pdf` layer): bytes are cut after the last `%%EOF` (legacy PDFs are followed by an HTML page), encrypted files are opened with the empty password, extractor panics become errors.
2. **Layout:** glyphs with positions are grouped into lines and words. Reading order of the PDF's text stream is not used. Typographic ligatures are expanded.
3. **Detection** (`detect.rs`): the title lines at the top of page 1 (up to the first label; a title can wrap onto two lines) decide `document` and `family`; `layout` is `legacy` for provisional acuses and payments that print `Tipo de periodicidad` and for provisional declarations that print `DATOS DE IDENTIFICACIÓN` / `Declaraciones::Página`.
4. **Header** (`header.rs`): every page repeats a block of `Label: value` pairs (two per line). A line is split at the labels it contains, labels are matched ignoring case and accents, labels wrapped around their value (`Fecha y hora de` / `presentación:`) are put back together, and a value wrapped onto the next line (long names, operation numbers) is appended. Legacy declarations print an uppercase grid without colons and are read by column. The first page wins; later pages only fill gaps.
5. **Body:** the lines that are not header or page footer, read by the reader of each document type (below).

## Errors and warnings

`DeclarationError`: `Pdf` (unreadable PDF or extractor failure), `EmptyPdf` (no text), `UnknownType` (title not recognized), `MissingOperationNumber`. Nothing else fails a parse.

`ParsedDeclaration::warnings` are `category: description` strings that never contain text from the document:

| Category | Meaning |
|---|---|
| `page-count` | The `Hoja N de M` footers announce a different number of pages than the PDF has |
| `operation-number` | A page prints a different operation number than page 1 |
| `concept-total` | The payable amounts of the concepts do not add up to the capture-line total |
| `capture-line` | The section has no 20-character line / total / validity date, or an amount is payable and there is no section |
| `seal` | No digital seal found |
| `bank-payment` | A payment record has no bank block, or some of its fields were not found |
| `header` | No RFC or filing date, or a date or the fiscal year did not parse |
| `payment-form` | No installment rows |
| `concepts` | Amount lines before the first concept were ignored |

## Output

JSON field names are the contract (`serde`, snake_case). Money is `i64` **centavos**: SAT prints whole pesos (`3,912`, `$12,284`, `(230)` for a negative), so amounts are multiples of 100 except in the annual deductions table. Dates are `YYYY-MM-DD`, times `YYYY-MM-DDTHH:MM:SS`; they are **Mexico local time** as printed (the PDFs carry no time zone). Identifiers (operation number, capture line, bank operation number) are strings. `PARSER_VERSION` is bumped with every change to shape or semantics.

```
ParsedDeclaration {
  parser_version: u32,
  family:   "provisional" | "annual" | "diot",
  layout:   "legacy" | "current",
  document: "declaration" | "acknowledgement" | "payment" | "payment_form",
  header:   Header,
  body:     Body,
  pages:    u32,            // pages with text
  warnings: [string],
}

Header {
  rfc, name,                       // legacy acuses/payments: surnames first, as printed
  curp,                            // legacy declarations only
  declaration_type,                // "Normal" | "Complementaria"
  complementary_type,              // "Modificación de Obligaciones", "Obligación no presentada"…
  periodicity,                     // "Mensual"; absent in legacy declarations
  period,                          // "Abril" | "Del Ejercicio" (annual)
  fiscal_year: u16,
  filed_at, medium, due_on, form_version,
  operation_number: string,        // payment form: the `Documento:` of its first row
  emitted_at,                      // payments and payment forms
}
```

Legacy acuses and payments print only `Complementaria` as the declaration type and give the subtype in each concept's note; the parser copies it into `complementary_type`. Legacy declarations print `Complementaria de <subtype>`, which is split the same way.

### Body (`body.kind`)

| `kind` | Document | Fields |
|---|---|---|
| `acknowledgement` | acuse (all families) | `concepts`, `capture_line`, `seal`, `income_types` (annual `INGRESOS QUE DECLARA` lines), `declared` (DIOT `Información que declara` rows as `Field`s; a group heading has an empty value; SAT's stray `vacio` rows are dropped) |
| `payment` | información registrada de pagos | `concepts`, `capture_line`, `bank_payment`, `seal` |
| `payment_form` | formato para pago (annual installments) | `adr`, `document_number`, `items: [InstallmentItem]`, `total_updated`, `total_to_pay`, `updated_on`, `capture_line` |
| `declaration` | provisional declaration | `obligations: [ObligationSection]`, `extra_sections: [Section]` |
| `annual` | annual declaration | `sections: [Section]`, `payment_detail` |
| `diot` | DIOT declaration | `totals`, `additional`, `informative`: `[Section]` |

- `PaymentConcept { index, name, note, a_cargo, parte_actualizada, recargos, subsidio_empleo, a_favor, cantidad_a_cargo, cantidad_a_pagar, extra }`: one `Concepto de pago N`. `index` is the printed number (zero-amount concepts are omitted from payment records, so a payment can have fewer concepts than its acuse). Amounts are absent when the line is not printed (legacy a-favor-only concepts have no `cantidad_*`). `note` is a legacy complementaria's `Complementaria de …` text. `extra` keeps any other `label: amount` line verbatim (annual first-installment amounts).
- `CaptureLine { value, total_to_pay, valid_until }`: `value` is the 20 characters without spaces. The block is read across pages: in current payments the value and total are at the bottom of page 1 and `Vigente hasta` is on page 2.
- `BankPayment { institution, paid_on, line, medium, amount, bank_operation_number, payment_key }`: the bank's record; `bank_operation_number` is the bank's `No. de Operación`, not the declaration's.
- `InstallmentItem { document, installment, installments, updated_amount, amount_to_pay }`: `document` is the operation number of the annual declaration being paid (`Documento: <op> Parcialidad: n/N`). The form has no operation number of its own, which is why it is copied into `header.operation_number`; the metadata `part` of the crawler's payment maps to `installment`.
- `seal`: the base64 `Sello digital`, one string.

### Generic declaration bodies (first version)

Declaration, annual and DIOT bodies are kept verbatim, not interpreted. A body is read in clusters of wrapped lines (lines at most 8.5 pt apart) split into columns:

- one uppercase cell away from the label column → a **heading** (it becomes `Field::section` / `Table::heading` / `Section::heading` of what follows),
- two columns, label then value → a `Field { label, value, section }` (text exactly as printed, `value` e.g. `12,000`, `NO`),
- three or more columns → a row of a `Table { heading, rows: [[cell…]] }` (blank cells are absent, so rows can be ragged).

`ObligationSection { code, name, fields, tables, payment_detail }`: current provisional declarations print the obligation in a subtitle on every page (consecutive pages with the same subtitle form one obligation); legacy declarations are split at their `DETERMINACIÓN DEL IMPUESTO …` headings. `payment_detail` (`PaymentDetail { code, name, fields }`) is the `DETALLE DEL PAGO` block; legacy blocks give SAT's concept code (`R122`, `R21`…). `Annual::sections` merges consecutive parts with the same heading (every annual page repeats the heading it continues) and moves `DETERMINACIÓN DEL PAGO …` to `payment_detail`.

Known gaps of this version (typed readers per obligation can replace the generic ones without changing the model):

- Headings are recognized by position and uppercase only, so a few table headers become sections and some wrapped labels split across two fields.
- Tables are rows of cell texts; the columns are not named and annual tables that wrap across pages are not joined.
- Only one taxpayer profile (persona física with actividad empresarial and salaries) has been seen: RESICO, arrendamiento, personas morales and platform declarations are read with the same generic rules.
- Annual operation numbers inside tables wrap into two lines and stay as two cells.
