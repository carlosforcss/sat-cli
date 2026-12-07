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
| `structure` | Declaration bodies: some cells fit no field or table row and were kept as rows of a table without columns |
| `obligations` | A declaration has no obligation, or an obligation's name is unknown (only its payment block is typed) |
| `payment-detail` | An obligation has no `DETALLE DEL PAGO`, or it has neither `CANTIDAD A PAGAR` nor an amount in favor |
| `personal-deductions` | An annual deductions table has a row that is not an RFC and an amount (the table stays generic) |
| `totals` | DIOT: no `TOTAL DE OPERACIONES QUE RELACIONA` |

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
| `annual` | annual declaration | `sections: [Section]`, `key_figures: [Field]`, `payment_detail`, `personal_deductions: [PersonalDeductions]` |
| `diot` | DIOT declaration | `totals`, `additional`, `informative`: `[Section]`, `key_figures: [Field]`, `operations`, `applied_incentives` |

- `PaymentConcept { index, name, note, a_cargo, parte_actualizada, recargos, subsidio_empleo, a_favor, cantidad_a_cargo, cantidad_a_pagar, extra }`: one `Concepto de pago N`. `index` is the printed number (zero-amount concepts are omitted from payment records, so a payment can have fewer concepts than its acuse). Amounts are absent when the line is not printed (legacy a-favor-only concepts have no `cantidad_*`). `note` is a legacy complementaria's `Complementaria de …` text. `extra` keeps any other `label: amount` line verbatim (annual first-installment amounts).
- `CaptureLine { value, total_to_pay, valid_until }`: `value` is the 20 characters without spaces. The block is read across pages: in current payments the value and total are at the bottom of page 1 and `Vigente hasta` is on page 2.
- `BankPayment { institution, paid_on, line, medium, amount, bank_operation_number, payment_key }`: the bank's record; `bank_operation_number` is the bank's `No. de Operación`, not the declaration's.
- `InstallmentItem { document, installment, installments, updated_amount, amount_to_pay }`: `document` is the operation number of the annual declaration being paid (`Documento: <op> Parcialidad: n/N`). The form has no operation number of its own, which is why it is copied into `header.operation_number`; the metadata `part` of the crawler's payment maps to `installment`.
- `seal`: the base64 `Sello digital`, one string.

### Declaration bodies

Provisional (current and legacy), annual and DIOT declarations are read by one engine (`body.rs`) whose output keeps everything printed: sections, label/value fields, tables with named columns, and typed key figures on top. What the engine could not read stays verbatim and is counted in a `structure` warning.

**Reading.** Body lines (the header block and page footers removed) are grouped into *clusters* (the wrapped lines of one printed row, at most 8.5 pt apart; the DIOT renderer wraps at 10.2 pt and spaces rows 12.2 pt, so the gap follows the dominant line spacing) and split into columns. A cluster is:

- a **heading** when it is one cell in a font of 7 pt or more: 8 pt headings are SAT's page-wide sections (`INGRESOS`, `DETERMINACIÓN`, `IVA ACREDITABLE`…), 7 pt ones the smaller blocks (`DETALLE DE INGRESOS COBRADOS DEL MES`; in annual declarations a capitalized heading centered on the page is a level between the two). SAT repeats the page heading at the top of every page it spans, so repeats are one section;
- a **table header** when it has several label cells and no value (or two cells that do not start where fields print their label). Wrapped header cells are joined (`NÚMERO DE FACTURAS` + `CANCELADAS`), also when the wrapped lines are centered over the column;
- a **row** right after a header: cells go to the last column that starts at or before them (numbers are right-aligned, so they sit right of their header); a row with one cell per column is read by position. A `Total` row ends the table. A label left of the first header cell (DIOT) is the row label under an unnamed first column (`""`). SAT cuts rows and tables at page breaks and prints the header again: the table is joined, a status wrapped across the break is finished from the first line of the next page, and operation numbers wrapped onto two lines (`2508604474` + `14`) become one token;
- a **field**: label and optional value (value right-aligned on the label's first line; legacy forms print it on the middle line of a wrapped label). Fields printed under a table row before the header repeats are that row's `details` (the per-month recargos under each month of the 12-month history). A field at the first label column closes the detail block above it.

Text printed above a header is the table's `caption`. Cells that fit nothing become rows of a table with no columns and a `structure` warning.

**Money.** `Field.amount_cents` is set when the value is an amount (`3,912`, `(230)`, `1,500.00`) and the label is not a count (`NÚMERO DE …`, `TRABAJADORES`): counts, `SÍ`/`NO` answers and text have none.

**12-month history.** A table of `MES`, one amount column, `ESTATUS`, `N° DE OPERACIÓN DE DECLARACIÓN` and `FECHA DE PRESENTACIÓN` whose rows all parse is a `History { caption, concept, rows, total_cents }` (in `Section.histories`) with `HistoryRow { month, amount_cents, status, operation_number, filed_on, details }`: what was filed in each earlier month of the year and under which operation. A blank amount cell is `null`. Tables with several amount columns (annual payroll) or any unparseable cell stay generic `Table`s.

```
Section        { heading, fields: [Field], tables: [Table], histories: [History], sections: [Section] }
Field          { label, value, amount_cents?, key? }            // amount_cents / key omitted when absent
Table          { caption, columns: [string], rows: [TableRow], total: TableRow? }
TableRow       { cells: [string]  /* one per column, "" when blank */, details: [Field] }
History        { caption, concept, rows: [HistoryRow], total_cents }
HistoryRow     { month, amount_cents, status, operation_number, filed_on, details: [Field] }
ObligationSection { code, name, sections: [Section], key_figures: [Field], payment_detail }
PaymentDetail  { code, name, fields: [Field] }
PersonalDeductions { category, accepted, items: [{ issuer_rfc, amount_cents }] }
```

**Provisional.** Current declarations print the obligation in a subtitle on every page (consecutive pages with the same subtitle form one obligation); legacy declarations start an obligation at each `DETERMINACIÓN DEL IMPUESTO …` heading and at a `DETALLE DEL PAGO` heading that follows a payment block (salary withholdings have no determination). Legacy `DETALLE DEL PAGO` + `R122 ISR …` are one heading: `ObligationSection.code` is SAT's concept code (`R122`, `R21`, `R12`) and `name` the text after it. The legacy salary payment block (`R12`) prints two columns of labels, each with its own values; it is read left column, then right. `payment_detail` is the `DETALLE DEL PAGO` block (all its fields; nothing else lives in it). `key_figures` repeats the fields that name a known amount, with `key` set (also on the field in `sections`/`payment_detail`); the first field with a label wins because SAT prints some totals twice, and labels are matched whole, so a reworded label is never mistaken for another figure.

| Obligation | Keys (`label` in the current layout / legacy) |
|---|---|
| ISR actividad empresarial y profesional | `ingresos_mes` (INGRESOS DEL MES / INGRESOS DEL PERIODO), `ingresos_total` (TOTAL DE INGRESOS DEL PERIODO / TOTAL DE INGRESOS), `ingresos_acumulables` (legacy TOTAL DE INGRESOS ACUMULABLES), `compras_y_gastos_periodo`, `compras_y_gastos_total` (legacy), `deducciones_total` (TOTAL DE DEDUCCIONES AUTORIZADAS), `perdidas_aplicadas`, `base_gravable`, `impuesto_causado` (IMPUESTO CAUSADO / ISR CAUSADO), `impuesto_periodo`, `pagos_anteriores` (PAGOS PROVISIONALES EFECTUADOS CON ANTERIORIDAD), `retenciones` (TOTAL DE ISR RETENIDO / IMPUESTO RETENIDO), `impuesto_a_cargo` (IMPUESTO A CARGO / ISR A CARGO), `impuesto_a_favor`, `saldo_a_favor` |
| ISR retenciones por salarios | `sueldos_pagados`, `sueldos_exentos`, `isr_retenido_sueldos`, `isr_retenido_registros`, `impuesto_a_cargo` |
| IVA | `actos_gravados_16`, `actos_exentos`, `iva_causado` (IVA A CARGO / IVA COBRADO DEL PERIODO A LA TASA DEL 16%), `iva_acreditable` (TOTAL DE IVA ACREDITABLE / IVA ACREDITABLE DEL PERIODO), `iva_retenido`, `iva_a_cargo` (CANTIDAD A CARGO of the determination), `saldo_favor_acreditado`, `impuesto_a_cargo`, `impuesto_a_favor`, `saldo_a_favor` |
| every obligation, from `DETALLE DEL PAGO` | `a_cargo`, `parte_actualizada`, `recargos`, `multa_correccion_fiscal`, `total_contribuciones`, `subsidio_empleo`, `total_aplicaciones`, `cantidad_a_cargo`, `cantidad_a_pagar`, `a_favor`, `cantidad_a_favor` |

An obligation whose name is not one of these (RESICO, arrendamiento, personas morales… have not been seen) is read with the same engine but only its payment block is typed, and an `obligations` warning says so.

**Annual.** `sections` follow SAT's headings (`DATOS DE NÓMINA`, `DETERMINACIÓN DE LA NÓMINA A DEDUCIR`, `SUBSIDIO PARA EL EMPLEO`, `ACTIVIDAD EMPRESARIAL Y SERVICIOS PROFESIONALES (HONORARIOS)` with nested `INGRESOS`, `DEDUCCIONES AUTORIZADAS`, `RESULTADO FISCAL`, `PAGOS PROVISIONALES`, `RETENCIONES DE ISR`, `ESTADO DE POSICIÓN FINANCIERA`, `DEDUCCIONES PERSONALES`, `DETERMINACIÓN DEL IMPUESTO`, `DATOS INFORMATIVOS`). `DETERMINACIÓN DEL PAGO ISR PERSONAS FÍSICAS` is `payment_detail` (declarations with nothing to pay or claim have none). `personal_deductions` holds the pre-loaded deductions (`RFC DEL EMISOR` / `MONTO DEDUCIBLE`, the RFC of the third party and decimal amounts) and `accepted` is the answer to `¿ACEPTAS Y RECONOCES LA INFORMACIÓN PRECARGADA…?`; their tables are not repeated in `sections`. `key_figures`: `nomina_deducible`, `nomina_a_deducir`, `nomina_no_deducible`, `subsidio_disponible_total`, `subsidio_disponible`, and under the business heading `ingresos_total`, `ingresos_acumulables`, `deducciones_autorizadas`, `utilidad_fiscal`, `perdida_fiscal`, `utilidad_gravable`, `ptu_pagada`, `perdidas_aplicadas`, `pagos_provisionales`, `isr_retenido_personas_morales`, `activo`, `pasivo`, `capital`; under `DETERMINACIÓN DEL IMPUESTO` `isr_ingresos_acumulables`, `isr_deducciones_personales`, `isr_base_gravable`, `isr_tarifa_anual`, `isr_pagos_provisionales`, `isr_retenido`, `impuesto_a_cargo_ejercicio`, `impuesto_a_favor_ejercicio`; plus the payment keys above.

**DIOT.** `totals` are the `TOTALES`, `VALOR DE ACTOS O ACTIVIDADES`, `IVA ACREDITABLE` and `IVA NO ACREDITABLE` sections (tables with multi-line headers; their rows start with an unnamed label column and a table can start at the bottom of one page and continue on the next), `additional` is `DATOS ADICIONALES`, `informative` everything else (`DATOS INFORMATIVOS`). `operations` is `TOTAL DE OPERACIONES QUE RELACIONA`, `applied_incentives` the answer to `¿APLICASTE ESTÍMULOS FISCALES?`. `key_figures` (label `row / column` for table cells): `actos_16_valor_total`, `actos_16_devoluciones`, `actos_16_valor_neto`, `actos_16_iva_pagado`, `iva_pagado_sin_importaciones`, `iva_pagado_total`, `iva_acreditable_total`, `iva_no_acreditable_total`, and from `DATOS ADICIONALES` `iva_retenido`, `actos_exentos`, `actos_exentos_importacion`, `actos_tasa_0`, `actos_no_objeto_nacional`, `actos_no_objeto_sin_establecimiento`.

**Checked against real documents** (private samples, never committed): every current and legacy provisional declaration of the sample account (131) matches its metadata (operation number, period, year, type, filing date), the sum of the obligations' `cantidad_a_pagar` equals the capture-line total of the acuse with the same operation number, each obligation's `a_cargo` and `cantidad_a_pagar` equal its acuse concept, the obligation names equal the crawler's `obligations`, and every history row's operation number, month and filing date equals the declaration the crawler lists under that operation (1,025 rows). Annual payable totals equal their acuse.

Known gaps:

- Only one taxpayer profile (persona física with actividad empresarial and salaries) has been seen: RESICO, arrendamiento, personas morales and platform declarations are read by the same engine, with typed figures only in the payment block, until a sample exists to learn their labels.
- Detail-block nesting depth is judged from font size, capitalization and centering; a new SAT layout can change which level a heading gets, never what is printed.
- A history header with no rows followed by detail fields (a month whose row SAT omitted) stays an empty `History` plus loose `fields`.
- `Table.rows` cells are verbatim strings: only histories, personal deductions and key figures are typed.
