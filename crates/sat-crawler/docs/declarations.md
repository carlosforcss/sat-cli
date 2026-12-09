# SAT declarations: crawler guide

Research notes for a `DownloadDeclarations` crawler that downloads declaration PDFs (declaración, acuse de recibo, declaración pagada) from the SAT portal. SAT has no public API for this. Everything below was observed in an authenticated FIEL session on 2026-12-02 against a **persona física with actividad empresarial y profesional** (monthly ISR AE/P + IVA, plus ISR retenciones por salarios; formerly RIF). Raw HTML/JS/JSON captures and sample PDFs are in a private folder outside this repository because they contain taxpayer data.

Every download endpoint and every listing endpoint except the legacy DyP grid was replayed with plain HTTP using only the session cookies copied out of the browser; `Buscar` and the PDF endpoints worked with no extra headers (the pages themselves send `X-Requested-With: XMLHttpRequest`, so send it too). The browser is only needed to **authenticate** (the FIEL form signs inside the page with JavaScript) and to drive the legacy ASP.NET WebForms grid.

## 1. Portal map

Entry page: `https://www.sat.gob.mx/portal/public/tramites/declaraciones-pf` (Svelte SPA; links are inside `button.btn-modality` accordions).

| App | Host | Covers | IdP | Stack | Listing | Download |
|---|---|---|---|---|---|---|
| Provisionales (new) | `pstcdypisr.clouda.sat.gob.mx` | Monthly/definitive declarations from **2022** (all obligations from 2025; only some before, see §6) | `loginda.siat.sat.gob.mx` WS-Fed | ASP.NET MVC + jQuery | JSON `POST /Consulta/Buscar` | `GET /Consulta/RecuperarArchivo*` |
| Provisionales (legacy DyP) | `ptscdecprov.clouda.sat.gob.mx` | Monthly declarations **2002–2024** | `loginda.siat.sat.gob.mx` WS-Fed | ASP.NET WebForms + UpdatePanel | HTML grid via postback | `GET /Paginas/Pdf.aspx?p=…` |
| Anual personas físicas | `anualpf.clouda.sat.gob.mx` | Annual declarations, **2019+** for this taxpayer | `login.mat.sat.gob.mx` OIDC | ASP.NET MVC (unobtrusive ajax) | HTML fragment `POST /Consulta/Buscar?Length=8` | `GET /GeneraArchivo/GeneraArchivoPdf` |
| Informativas (DIOT…) | `pstcdi.clouda.sat.gob.mx` | DIOT and other informative returns, new platform **2025+** | `loginda.siat.sat.gob.mx` OAuth (PKCE) | Same family as `pstcdypisr` | JSON `POST /Consulta/Buscar` | `GET /Consulta/RecuperarArchivo` |
| Plataformas tecnológicas | `ptscpteweb.clouda.sat.gob.mx/PlaTec` | ISR/IVA via platforms, 2020+ | `loginda.siat.sat.gob.mx` | Same family as `pstcdypisr`, path prefix `/PlaTec` | JSON `POST /PlaTec/Consulta/Buscar` | not exercised (no data for this profile) |

Other links found on the entry page but not needed for this profile: `ptscf100.clouda.sat.gob.mx` (ISR on repatriated foreign resources), `ptscpteinf.clouda.sat.gob.mx` (IEPS informativas), `ddcontazr.clouda.sat.gob.mx` / `pstcdi` (operaciones relevantes, REFIPRES), `ptscdecnot.clouda.sat.gob.mx` (notarios), and the RIF "Mis Cuentas" consult launcher `https://rfs.siat.sat.gob.mx/PTSC/RFS/menu/faces/pages/lanzador.jsf?url=/PTSC/DPS/RIF/...` linked from `ptscdecprov`.

Document kinds (`tipoDocumento`) are shared by every app:

| `tipoDocumento` | Menu label | Content |
|---|---|---|
| `1` | Consulta de la declaración | Full declaration form (all captured amounts) |
| `2` | Declaraciones pagadas | "Información registrada de pagos": declaration + bank payment section. Only declarations with a payment appear |
| `3` | Acuse de recibo | Acknowledgement with línea de captura and sello digital |
| `4` | Consulta por obligación | Declaration restricted to selected obligations (`pstcdypisr`, `pstcdi`, `PlaTec` only) |

## 1b. Declaration catalog

Every "Inicia el trámite" tab of `declaraciones-pf` and `declaraciones-pm` (harvested 2026-12-03), mapped to the application that files *and consults* it. Contract families:

- **JSON search**: `#__AjaxAntiForgeryForm` token, `POST {base}/Consulta/Buscar` with base64 JSON, `GET {base}/Consulta/RecuperarArchivo[Pagadas|Obligaciones]` (§3).
- **Form fragment**: `form#frmBuscar` → `POST /Consulta/Buscar?Length=8` HTML panels with `generaArchivo(...)`, `GET /GeneraArchivo/GeneraArchivoPdf` (§5).
- **WebForms**: legacy DyP grid + `Pdf.aspx` (§4).

| SAT tab → trámite | Who | Application | Family | Consult menu | Crawler `DeclarationKind` |
|---|---|---|---|---|---|
| Provisionales: ISR e IVA **RESICO**, retenciones por salarios (2022+), actividad empresarial PODEBI, actividad empresarial y profesional / arrendamiento / IVA (2025+); PM: ISR, IVA, retenciones (new) | PF, PM | `pstcdypisr` | JSON search | declaración, por obligación, pagadas, acuse | `Provisional` |
| Provisionales: actividad empresarial y profesional / arrendamiento / IVA (2024 and earlier), IEPS, "Impuesto sobre la renta", IEPS; PM: ISR, IVA, IEPS, otras retenciones (previous) | PF, PM | `ptscdecprov` | WebForms | declaración, por obligación, pagadas, acuse | `Provisional` |
| Provisionales: ISAN (declaración y pago provisional) | PF, PM | none: paper formats 14 and 11 | — | — | not applicable |
| Provisionales: ISR por recursos del extranjero retornados | PF, PM | `ptscf100` | JSON search (+ aviso consults `/Consulta/ConsultaAviso?tipoDocumento=17/18`) | declaración, pagadas, acuse, aviso | not yet |
| PM: consulta declaración de retorno de inversiones | PM | `forma100` | Form fragment | declaración, acuse, pagadas | not planned: its search returned this taxpayer's **annual** declarations (same operation numbers as `anualpf`) |
| **Plataformas tecnológicas**: ISR por ingresos vía plataformas, IVA retenciones (PF); pagos de IVA y retenciones de ISR/IVA (PM) | PF, PM | `ptscpteweb/PlaTec` | JSON search under `/PlaTec`; years 2020+ (`2019` → `ErrorConsulta`) | declaración, por obligación, pagadas, acuse | `DigitalPlatforms` |
| Plataformas tecnológicas: informativa | PF, PM | `ptscpteweb` (root) | Form fragment (adds `generaArchivoExcel`, `generaArchivoUploader`) | declaración, acuse | not yet |
| Anual PF: sueldos, actividad empresarial, arrendamiento, intereses, …, **RESICO**, RIF, REFIPRES, enajenación de acciones | PF | `anualpf` | Form fragment | declaración, acuse, pagadas | `Annual` |
| Anual PM (current `MoralesV2` and previous) | PM | `anualpm` | not inspected: a persona física gets `Home/RazonInvalida` | — | not yet (needs a PM e.firma) |
| Informativas: DIOT (2025+), operaciones relevantes, REFIPRES, DIEMSE, consorcio petrolero (Formas 81/63/76) | PF, PM | `pstcdi` | JSON search + `tipoConcepto` | declaración, acuse | `Informative` |
| Informativas: consultas REFIPRES/DIEMSE/consorcio/operaciones relevantes (previous) | PF, PM | `ddcontazr` (`/ConsultaDocumentoDigital`, IdP `login.siat.sat.gob.mx`) | Other (own WebForms: `ddlTipoDoc`, `ddlEjercicio`, …) | consulta e impresión | not yet |
| Informativas: DIOT before 2025, Multi-IEPS, DIM, donativos > 100 mil, préstamos | PF, PM | `www.acuse.sat.gob.mx/ReimpresionInternet` (classic ASP) | Other | reimpresión de acuses | not yet |
| Informativa IEPS por juegos con apuestas y sorteos digitales | PF, PM | `ptscpteinf` | JSON search | declaración, acuse | not yet |
| DeclaraNOT (notarios) | PF | `ptscdecnot` | Form fragment with extra fields (`IdDocumentoConsulta`, `RFCTerceros`, `NombreTerceros`) | declaración/avisos, acuse | not yet |
| PM: depósitos en efectivo | PM | `ptscide` | — (persona física: "No está autorizado") | — | not yet |
| PM: partes relacionadas | PM | `forma76a` | — (persona física: "No está autorizado") | — | not yet |
| DPA (hoja de ayuda), derechos de minería (`portalconminazr`), devoluciones, visores | — | — | — | — | not declarations with acuses in scope |

RESICO is not a separate application: SAT files and consults RESICO monthly declarations in `pstcdypisr` (first modality, "ISR e IVA RESICO") and the RESICO annual return in `anualpf`. The crawler identifies which regime a provisional declaration belongs to through its obligations (`Declaration::obligations`, from "Consulta por obligación", §3.3): for this taxpayer `0112` ISR retenciones por salarios, `0161` ISR actividad empresarial y profesional, `0301` IVA personas físicas. RESICO obligation codes were not observable with this taxpayer. Apps answer `SinConceptosPresentados` when a year has no obligations.

Right after signing in to `pstcdypisr`, these applications opened without another sign-in: `PlaTec`, `ptscpteweb`, `ptscf100`, `ptscpteinf`, `ptscdecnot`, `forma100`, `ptscide`, `forma76a`, `anualpm`. `ddcontazr` asked for a sign-in on `login.siat.sat.gob.mx`. For this taxpayer, `PlaTec`, `ptscpteweb`, `ptscf100`, `ptscpteinf`, and `ptscdecnot` returned no documents for 2019–2026.

## 2. Authentication

### 2.1 Flow

Navigating to any app while unauthenticated returns `302` to its IdP. A session at one IdP is **not** a session at the other: `loginda.siat.sat.gob.mx` (provisionales, legacy DyP, DIOT, plataformas) and `login.mat.sat.gob.mx` (anual) each need their own FIEL submission. Within `loginda`, the legacy DyP app reused the session created for `pstcdypisr`; `pstcdi` (OAuth, different client) asked again after ~20 minutes and then `ptscpteweb` reused that one. Treat every app as "may need login" and detect it by URL.

Generic step (replaces the current host-specific `try_to_login_with_fiel`):

1. `page.goto(app_url)` and wait for navigation.
2. If the URL host is not a `login*.sat.gob.mx` host → already authenticated.
3. If `#fileCertificate` is absent and `#buttonFiel` exists (loginda CIEC page) → click `#buttonFiel`, wait for navigation (`…/nidp/app/login?id=fiel…`).
   `login.mat.sat.gob.mx` (`id=contr-dual-eFirma-totp`) shows the FIEL form directly.
4. Upload `.cer` to `#fileCertificate` and `.key` to `#filePrivateKey` with `DOM.setFileInputFiles` (existing `FielSource::materialize` pattern); the page fills the read-only `#rfc` from the certificate.
5. Type the key password into `#privateKeyPassword`, click `#submit` (`onclick="firmar(event)"`: signs in-page, posts `#certform`).
6. Success: the URL host equals the app host (observed redirects: `loginda …/wsfed/ep` → `https://pstcdypisr.clouda.sat.gob.mx/`; `login.mat …/oauth/nam/authz` → `POST https://anualpf.clouda.sat.gob.mx/Home/Index` 302 → `/`).
   Failure: still on the login host; message in `#divError` (FIEL) or `#msgError` (CIEC).

FIEL form selectors are identical on both IdPs and on the CFDI/CSF logins already in this crate.

CIEC (not exercised here): loginda shows `#rfc` (`Ecom_User_ID`), `#password` (`Ecom_Password`), `#userCaptcha`, CAPTCHA image in `#divCaptcha img`, `#submit`. `login.mat` has a `#contrasena` button (`clickContrasenia()`) to switch to the password form. The existing CIEC login (2Captcha) should work for loginda; `login.mat`'s password page was not inspected.

### 2.2 Session lifetime and expiry detection

- `anualpf`: idle timeout 19 min (`finDeSession = 19` in page JS); `ptscdecprov`: 900 s (`finSession = 900`).
- Unauthenticated/expired HTTP requests return **302** to the IdP:
  - `pstcdypisr` → `https://loginda.siat.sat.gob.mx/nidp/wsfed_provisionalesISRcont.jsp?wa=wsignin1.0&wtrealm=https%3a%2f%2fpstcdypisr…`
  - `ptscdecprov` → `https://loginda.siat.sat.gob.mx/nidp/wsfed_DyP.jsp?wa=wsignin1.0&wtrealm=…`
  - `anualpf` → `https://login.mat.sat.gob.mx/nidp/oauth/nam/authz?client_id=c948bdb9-…`
  - `pstcdi` → `https://loginda.siat.sat.gob.mx/nidp/oauth/nam/authz?client_id=37fdcbb5-…`
- Build the `reqwest` client with `redirect::Policy::none()`; a 3xx means "session expired → re-authenticate in the browser and refresh cookies". A 200 that is not `%PDF` is an error page.

### 2.3 Cookies

`page.get_cookies()` returns cookies for the current page URL, so collect them **while the page is on that app's host**. All are host-only on the app domain:

| App | Cookies |
|---|---|
| `pstcdypisr` | `FedAuth`, `FedAuth1`, `SAT.Provisionales.ISR.Cookie`, `__RequestVerificationToken` |
| `ptscdecprov` | `FedAuth`, `FedAuth1`, `FedAuthCont`, `__RequestVerificationToken` |
| `anualpf` | `Sat.DeclaracionesAnualesFisicas.Cookie`, `.AspNet.DecAnuPf.Session`, `__RequestVerificationToken` (+ AppInsights `ai_*`) |

`crate::utils::build_http_client(cookies)` already turns these into a `Cookie` header.

### 2.4 JavaScript dialogs (blocking)

`ptscdecprov` opens `confirm("¿Desea presentar su declaración del Régimen de Incorporación Fiscal?")` on load for taxpayers with RIF history (`ConfirmarRIF`; siblings `ConfirmarPMS`, `ConfirmarHidrocarburos`). While open, navigation and `evaluate` hang. Dismissing it (accept = false) makes the page auto-post `/` → `302` → `/Paginas/ConfigDeclaracion.aspx` with the real menu. In chromiumoxide, subscribe before navigating:

```rust
use chromiumoxide::cdp::browser_protocol::page::{EventJavascriptDialogOpening, HandleJavaScriptDialogParams};

let mut dialogs = page.event_listener::<EventJavascriptDialogOpening>().await?;
let dialog_page = page.clone();
tokio::spawn(async move {
    while let Some(event) = dialogs.next().await {
        tracing::debug!(message = %event.message, "dismissing SAT dialog");
        let _ = dialog_page.execute(HandleJavaScriptDialogParams::new(false)).await;
    }
});
```

## 3. `pstcdypisr` — Provisionales (new platform)

Pages (`Consultas` dropdown): `/Consulta/Consulta?tipoDocumento={1|2|3|4}`. Presenting is `/Declaracion/Temporales` — never touch it.

Page elements: anti-forgery token `#__AjaxAntiForgeryForm input[name=__RequestVerificationToken]`; filters `#IdDeclaracion` (only `001` "Provisionales y Definitivas de Impuestos Federales"), `#TipoDeclaracion`, `#TipoComplementaria`, `#Ejercicio`, `#FechaPresentacion`, `#Periodicidad`, `#Periodo`, `#FechaCausacion`, `#NumeroOperacion`, `#LineaCaptura`; search `a#btnBuscar`; results `table#tableResult` / `#tableBody` with `a#linkDescargaPDF`. Logic lives in `/Scripts/declaracion/consultas.min.js`; the crawler does not need the UI.

All POSTs: `Content-Type: application/x-www-form-urlencoded; charset=UTF-8`, `X-Requested-With: XMLHttpRequest`, form field `__RequestVerificationToken` (from the page HTML — fetch `GET /Consulta/Consulta?tipoDocumento=3` and regex `name="__RequestVerificationToken" type="hidden" value="([^"]+)"`). A POST without the token returns `500`.

### 3.1 Profile: `POST /Consulta/Catalogo`

Body: `__RequestVerificationToken`. Response JSON: `{Catalogos: [b64 xml ejercicio, periodicidad, periodo, tipoDeclaracion], TipoContribuyente: "F", Regimen: 38, PrimerEjercicioISR: "2022"}`. `PrimerEjercicioISR` is the first year the UI offers → lower bound for the year loop.

### 3.2 Listing: `POST /Consulta/Buscar`

Body: `__RequestVerificationToken`, `data = base64(JSON)`:

```json
{"tipoDocumento":"3","idDeclaracion":"001","tipoDeclaracion":"","tipoComplementaria":"",
 "ejercicio":"2025","periodicidad":"","periodo":"","fechaCausacion":"","fechaPresentacion":"",
 "numeroOperacion":0,"lineaCaptura":"","conceptos":[]}
```

Only `idDeclaracion` and `ejercicio` are required; one request per year returns every declaration of that year (no paging observed; max 15 rows/year here).

Response: `{"IsValid":true,"IdMensaje":"","Declaraciones":"<JSON string>"}` — `Declaraciones` is a **JSON-encoded string**; parse twice. Empty year: `{"IsValid":false,"IdMensaje":"NoResultadoConsulta","Declaraciones":""}` (not an error). Row:

```json
{"TipoDeclaracion":"Normal","TipoComplementaria":"","Periodo":"Diciembre","NumeroOperacion":262060018722,
 "LineaCaptura":"04260…","FechaDeclaracion":"23/01/2026","Obligaciones":null,"FechaCausacion":"20/01/2026",
 "Periodicidad":"1-Mensual","Estatus":0}
```

- `NumeroOperacion` is a 12-digit JSON number (fits `u64`); `LineaCaptura` is `""` when nothing was payable.
- `tipoDocumento` changes the set: `1` and `3` return all declarations; `2` only paid ones (2025: 9 of 14).
- `Estatus` is `0` for every row with `tipoDocumento` 1/2/3; only `tipoDocumento=4` returned `1` ("Vigente"). Do not derive validity from it outside `4`.
- Dates are `dd/mm/yyyy`.

### 3.3 Obligations: `POST /Consulta/CatalogoConcepto`

Same body shape as `Buscar` with `tipoDocumento:"4"`. Response `{"IsValid":true,"catalogoConcepto":{"0112":"ISR retenciones por salarios","0161":"ISR personas físicas. Actividad empresarial y profesional","0301":"Impuesto al Valor Agregado. Personas físicas"}}`. Passing those keys as `conceptos` to `Buscar` fills `Obligaciones` (`"0112,0161,0301"`). This is the cheapest per-year profile probe (see §8).

Auxiliary: `POST /Consulta/CatalogoComplementaria` (`tipoDeclaracion=002` → `{"002":"Dejar sin efecto obligación","003":"Modificación de Obligaciones","004":"Obligación no presentada"}`), `POST /Consulta/CatalogoPeriodo` (`periodicidad=M` → base64 XML).

### 3.4 Download

| Kind | URL |
|---|---|
| Declaración | `GET /Consulta/RecuperarArchivo?enLinea=0&tipoDocumento=1&numeroOperacion={op}&ejercicio={year}` |
| Acuse | `GET /Consulta/RecuperarArchivo?enLinea=0&tipoDocumento=3&numeroOperacion={op}&ejercicio={year}` |
| Pagada | `GET /Consulta/RecuperarArchivoPagadas?enLinea=0&tipoDocumento=2&numeroOperacion={op}&ejercicio={year}` |
| Por obligación | `GET /Consulta/RecuperarArchivoObligaciones?enLinea=0&tipoDocumento=4&numeroOperacion={op}&ejercicio={year}&conceptos=0112,0161` (not downloaded in this session) |

`200 application/pdf`, `Content-Disposition: attachment; filename={RFC}.{regimen}.{year}.pdf` — **the filename is identical for every month**; name files by `numeroOperacion` + kind. Latency: acuse ~0.4 s, declaración ~0.3 s, pagada **~32 s** (use ≥ 90 s timeouts). `ejercicio` is the fiscal year of the row (the year used in `Buscar`), not the filing date.

## 4. `ptscdecprov` — Provisionales legacy (DyP, ≤ 2024)

Root `/` → (dismiss dialog, §2.4) → `/Paginas/ConfigDeclaracion.aspx`. Menu (`#menu a`):

| Label | URL |
|---|---|
| Consulta de la declaración | `/Paginas/ConsultaDeclaracion.aspx` |
| Consulta por obligación | `/Paginas/PaginaObligacionesPresentadas.aspx` (different form, not exercised) |
| Declaraciones pagadas | `/Paginas/ConsultaDeclaracionesPagadas.aspx` |
| Acuse de recibo de la declaración | `/Paginas/ReimpresionAcuse.aspx` |

`ConsultaDeclaracion`, `ConsultaDeclaracionesPagadas` and `ReimpresionAcuse` share one user control (prefix `MainContent_wucConsultasDeclaracion_`):

| Element | Selector | Notes |
|---|---|---|
| Declaración | `#MainContent_wucConsultasDeclaracion_wucDdlDeclaracion_ddlCatalogo` | `001` Provisional o Definitiva (default), `005` Otros Conceptos, `006` Acumulación PM, `013` Región Fronteriza |
| RFC | `#MainContent_wucConsultasDeclaracion_txtRFC` | prefilled |
| Tipo | `#MainContent_wucConsultasDeclaracion_wucDdlTipoDeclaracion_ddlCatalogo` | optional |
| Periodicidad | `#MainContent_wucConsultasDeclaracion_wucDdlPeriodicidad_ddlCatalogo` | optional (`M,T,Q,S,L,J,Y,N`) |
| Ejercicio | `#MainContent_wucConsultasDeclaracion_wucDdlEjercicioFiscal_ddlCatalogo` | `2002…`; required |
| Buscar | `#MainContent_btnBuscar` | async postback (`X-MicrosoftAjax: Delta=true`) |
| Results | `table#MainContent_wucConsultasDeclaracion_gvDeclaraciones` | header row + one row per declaration |
| Row link | `#MainContent_wucConsultasDeclaracion_gvDeclaraciones_lbtnNumOp_{i}` | text = No. de operación; `href=javascript:__doPostBack('ctl00$MainContent$wucConsultasDeclaracion$gvDeclaraciones$ctl{i+2:02}$lbtnNumOp','')` |
| PDF viewer | `iframe#frameDyP` | `src` becomes `Pdf.aspx?p={token}&#toolbar=0` |

Grid columns: `No. de Operación | Tipo de Declaración | Tipo de Complementaria | Línea de Captura | Fecha Presentación | Período`. Empty result: text `Los datos ingresados no retornan ningún resultado. Favor de verificar.` and **`#MainContent_btnBuscar` disappears** — reload the page for every year instead of reusing it.

Per year:

1. `goto /Paginas/{page}.aspx`, wait for `#MainContent_btnBuscar`.
2. Select the year (`select` + `change`), click Buscar, wait for the grid or the empty-state text.
3. For each row `i`: clear `#frameDyP` `src`, click `lbtnNumOp_{i}`, wait until `#frameDyP` `src` contains `Pdf.aspx`, read it, `GET https://ptscdecprov.clouda.sat.gob.mx/Paginas/Pdf.aspx?p={token}` (drop the `#toolbar` fragment) with cookies.

The postback response is an UpdatePanel delta containing `$('#frameDyP').attr('src','Pdf.aspx?p=…&#toolbar=0')` and a `Descargar` button with `Pdf.aspx?p=…&esDescarga=1`. A pure-HTTP client could replay the postback (`__EVENTTARGET`, `__VIEWSTATE`, `__EVENTVALIDATION`, `ctl00$smDYP`, `__ASYNCPOST=true`) and regex that string, but driving the page is simpler and was verified.

`Pdf.aspx` returns `200 application/pdf; charset=utf-8`, `inline; filename=Declaracion.Acuse.0.pdf` (same name for every document), and the token stayed valid for a second request. From `ReimpresionAcuse` it is the acuse; from `ConsultaDeclaracion` it is the full declaration. `ConsultaDeclaracionesPagadas` 2021 returned the empty-state message (no payments that year), so its PDF was not observed.

Years with rows for this taxpayer: 2019 (12, Aug–Dec), 2020 (30), 2021 (26), 2022 (16), 2023 (14), 2024 (12); 2015–2018 and 2025 empty.

## 5. `anualpf` — Declaración anual personas físicas

Menu: `Presentar declaración` `/Perfil/Temporales` (never touch), `Consultar declaración` `/Consulta/Consulta?tipoDocumento=1`, `Impresión de acuse` `…=3`, `Declaraciones pagadas` `…=2`.

### 5.1 Listing

The page has `form#frmBuscar` (`action=/Consulta/Buscar?Length=8`, `data-ajax-update="#divFiltro"`). Fields (serialize the form and override `IdEjercicio`):

```
__RequestVerificationToken=<form token>&IdDocumento={1|2|3}&IdDeclaracion=002&Rfc={RFC}
&IdTipoDeclaracion=&IdPeriodo=&IdEjercicio=2024&FechaPresentacion=&FechaPresentacion=&NumeroOperacion=&LineaCaptura=
```

(`IdPeriodo`: `035` Del Ejercicio, `043` Del Ejercicio por Defunción; empty = all.) The response is an HTML fragment. Results are in `#divResultado .panel.panel-default`, one panel per **document**:

- heading `a[data-toggle=collapse]` text: `"{Tipo} / {Periodo}"`, e.g. `Normal / Del Ejercicio`, `Complementaria / Del Ejercicio`, `Parcialidad 2 / Del Ejercicio`;
- body: label/value pairs `Período:`, `No. de Operación:`, `Línea de Captura:`, `Tipo de Declaración:`, `Tipo de Complementaria:`, `Fecha de Presentación:`;
- download: `img[onclick^="generaArchivo("]` → `generaArchivo(250241211224, 3, 'https://wu1dcaprostadeclara2024.blob.core.windows.net/contenedoracuse/Recepcion.{RFC}.6.2024.{guid}.2.pdf', 2024)` → `(numeroOperacion, tipoDocumento, uriBlob, ejercicio)`.

Empty year: `#divResultado` is empty (no panels). One operation can have several documents: acuse `…{guid}.pdf` plus `…{guid}.2.pdf`, `…{guid}.3.pdf` ("FORMATO PARA PAGO DE CONTRIBUCIONES FEDERALES", one per parcialidad). Blob containers by kind: `contenedordeclaracionpdf/Declaracion.{RFC}.6.{year}.{guid}.pdf` (1), `contenedordeclaracion/{RFC}.6.{year}.{guid}.xml` (2), `contenedoracuse/Recepcion.{RFC}.6.{year}.{guid}[.n].pdf` (3). The blob URL itself returns `409` — it must go through the app.

`generaArchivoObligacion(numeroOperacion, tipoDocumento, idObligacion)` → `/GeneraArchivo/GeneraArchivoPdfObligacion?...&idObligacion=` also exists in the page JS (not observed in results).

### 5.2 Download

`GET /GeneraArchivo/GeneraArchivoPdf?enLinea=0&numeroOperacion={op}&tipoDocumento={1|2|3}&uriBlob={url-encoded uriBlob}&ejercicio={year}` → `200 application/pdf`, `attachment; filename={RFC}.6.{year}.pdf`. Verified for 1 (0.3 s), 2 (4.7 s, from the `.xml` blob) and 3 including `.2.pdf`. Unencoded `uriBlob` also works; encode anyway.

Years with documents: 2019 (2), 2020–2023 (1 each), 2024 (3 operations / 5 documents), 2025 (1); 2015–2018 empty.

## 6. `pstcdi` — Declaraciones informativas (DIOT)

Menu: `Consultar declaración` `/Consulta/Consulta/1`, `Impresión de acuse` `/Consulta/Consulta/3` (path segment, not query string). Same token and `Buscar` contract as §3 with an extra required `tipoConcepto` (`#TipoConcepto`: `9002` DIEMSE, `9003` Forma 81, `9004` Forma 63, `9005` Forma 76, **`9006` DIOT**):

```json
{"tipoDocumento":"3","idDeclaracion":"001","tipoConcepto":"9006","tipoDeclaracion":"","tipoComplementaria":"",
 "ejercicio":"2025","periodicidad":"","periodo":"","fechaCausacion":"","fechaPresentacion":"",
 "numeroOperacion":0,"lineaCaptura":"","conceptos":[]}
```

Rows add `EstadoDeclaracion` (`1` = Vigente) and `IdPeriodo` (`"012"`), which the download needs:

`GET /Consulta/RecuperarArchivo?enLinea=0&tipoDocumento={1|3}&numeroOperacion={op}&ejercicio={year}&tipoArchivo=0&periodo={IdPeriodo}&tipoConcepto=9006` → PDF, `filename=Acuse_{op}_{IdPeriodo}{year}.pdf` / `Decla_{op}_{IdPeriodo}{year}.pdf`.

DIOT Excel (`tipoArchivo=1`) is asynchronous: `GET /Consulta/CrearArchivoExcelDiot?…` then poll `GET /Consulta/ConsultarEstadoDiotExcelDiot?…` until `{"EsValido":true}`, then `GET /Consulta/RecuperarArchivo?…&tipoArchivo=1…` (from page JS, not exercised).

Years with DIOT here: 2025 (11), 2026 (9); 2022–2024 `NoResultadoConsulta` (pre-2025 DIOT was filed outside this platform and was not researched).

## 7. `ptscpteweb` — Plataformas tecnológicas

Menu under `/PlaTec/Consulta/Consulta?tipoDocumento={1|2|3|4}`; filters `#IdDeclaracion` (`001`), `#TipoDeclaracion`, `#Ejercicio` (2020+), `#Periodo` (`001`–`012`). `POST /PlaTec/Consulta/Buscar` accepts the §3.2 body; every year 2023–2026 answered `NoResultadoConsulta` for this taxpayer, so row shape and download URLs are unverified ([INFERENCE] same `RecuperarArchivo` family under `/PlaTec`).

## 8. Profile → crawl plan

Which apps contain data depends on the regimes and years. For this taxpayer:

| Fiscal year | `pstcdypisr` obligations (`CatalogoConcepto`) | `ptscdecprov` | `anualpf` | `pstcdi` DIOT |
|---|---|---|---|---|
| 2019–2021 | — (before `PrimerEjercicioISR`) | ISR AE/P + IVA | ✓ | — |
| 2022–2024 | `0112` ISR retenciones por salarios only | ISR AE/P + IVA (a **second** monthly declaration with different operation numbers) | ✓ | — |
| 2025+ | `0112`, `0161` ISR AE/P, `0301` IVA PF | — | ✓ | ✓ |

So for 2022–2024 a month has two acuses, one per app; never deduplicate across apps by period.

How other persona-física profiles map (from the entry page's labels; not verified with data):

| Profile | Apps |
|---|---|
| Actividad empresarial / profesional, arrendamiento, IVA | `pstcdypisr` (2025+, retenciones 2022+), `ptscdecprov` (≤ 2024), `anualpf`, `pstcdi` (DIOT 2025+) |
| RESICO | `pstcdypisr`, `anualpf` |
| Plataformas tecnológicas | `ptscpteweb/PlaTec`, `anualpf` |
| Sueldos y salarios only | `anualpf` |
| RIF (2014–2021) | Mis Cuentas RIF consult (`rfs.siat.sat.gob.mx`, not researched) |

Recommended selection logic:

1. Default: query every app above for every year in range. Empty years are a cheap `NoResultadoConsulta` / empty fragment, and this avoids missing documents when the profile is wrong.
2. Optional narrowing: take regimes from the CSF (`sat_crawler::csf::CsfClient`, or `DownloadCsf`) and/or `pstcdypisr` `Catalogo` (`PrimerEjercicioISR`) + `CatalogoConcepto` per year; skip kinds the profile can never use. This is the caller's choice through `DeclarationFilters::kinds`, not a hard-coded guess.

## 9. Implementation in `sat-crawler`

`CrawlerType::DownloadDeclarations` (public API in the crate README). Layout:

| File | Role |
|---|---|
| `crawls/download_declarations.rs` | Orchestration: per kind → per application (`apps::applications`) → sign in → per document → per fiscal year (newest first, from the application's first year) → list → obligations → `should_download` → download → event |
| `crawls/steps/login_portal.rs` | `ensure_session(page, crawler, app_url)`: §2.1 for both IdPs, plus `dismiss_dialogs` (§2.4) |
| `declarations/mod.rs` | Cookie-jar `reqwest` client (no redirects; 3xx = `SessionExpired`), PDF magic check, token/date helpers |
| `declarations/apps.rs` | Registry: `DeclarationKind` → `Application`s; `JsonApp` descriptors (base URL incl. virtual directory, consult path style, concepts, obligations, payment, first year) |
| `declarations/json_portal.rs` | §3 and §6: token, concepts, `Buscar`, `CatalogoConcepto` obligations, download URLs |
| `declarations/annual.rs` | §5: search form, result-fragment parser, `GeneraArchivoPdf` URLs |
| `declarations/legacy.rs` | §4: page URLs, grid/empty-state parser, `Pdf.aspx` URL from the iframe |

Behavior:

- Public selector is `DeclarationKind` (`Provisional`, `DigitalPlatforms`, `Annual`, `Informative`); `Declaration::source` names the application. `Provisional` queries `pstcdypisr` then `ptscdecprov`.
- FIEL only; CIEC fails before Chromium starts (`ConfigError::DeclarationsRequireFiel`) because the CIEC paths of these IdPs are unverified (§10).
- One Chromium page for the whole run. Each application signs in if SAT redirects to an IdP; the HTTP client is built from that page's cookies.
- Each (application, document, year) gets three attempts. `SessionExpired` signs in again first. A listing SAT still refuses (`IsValid: false` with a message other than `NoResultadoConsulta`) is skipped and reported as `CrawlProgress::DeclarationsQueryRejected`; the run fails only if SAT refused every listing. Any other listing failure fails the run; a single PDF failure is a `DownloadFailed` event.
- Documents already handed to the handler are tracked by `(source, document, operation_number, part)` so a retried year never repeats events.
- `Informative` queries every concept the page offers; `Payment` is skipped there (no such page).
- For applications with "Consulta por obligación" (`pstcdypisr`, `PlaTec`), a year with listings also costs `CatalogoConcepto` + one `Buscar` with all codes (`tipoDocumento=4`), cached per application and year; each declaration gets the matching `obligations`.
- `PlaTec` starts at fiscal year 2020 (2019 answers `ErrorConsulta`); its listings were exercised for 2020–2026 (all `NoResultadoConsulta` for this taxpayer), its download URLs come from its page script and are unverified with real documents. In December 2026 the paid-declaration (`Payment`) listing of fiscal year 2026 answered `ErrorConsulta` on every attempt for one production taxpayer; it is skipped.

Quirks found while implementing (all handled in code):

- **`#buttonFiel` ignores clicks until the page's scripts bind it.** The first click right after load did nothing for 60 s; the step clicks again every 5 s.
- **The FIEL form reads both files asynchronously.** Submitting right after `setFileInputFiles` fails with "Certificado, Clave privada o contraseña de Clave privada inválidos". Wait until `#rfc`, `#txtCertificate`, and `#txtPrivateKey` have values before typing the password.
- **`FedAuth` is missing right after the e.firma redirect.** On landing at `pstcdypisr` the browser held only `SAT.Provisionales.ISR.Cookie` and `__RequestVerificationToken`; HTTP requests with those got `302` to loginda, and re-reading cookies for 20 s did not help. Opening the application URL once more makes SAT issue `FedAuth`/`FedAuth1`. `connect` reads cookies for the application URL (`Network.getCookies` with `urls`), probes the acuse consult page, and reopens the application until the probe is accepted. Only redirects to a `login*` host count as an expired session.
- **loginda may pass through or stall on a login page without a form** when an IdP session already exists (seen for `pstcdi` after signing in to `pstcdypisr`). The step reopens the application after 15 s without a form, and returns as soon as the page reaches the application host.
- **DIOT concepts are not in the server HTML.** `#TipoConcepto` is filled by script from `var conceptos = "<JSON string>";` in the consult page; that literal is parsed instead.
- **Legacy year selection must not fire `change`.** The crawler sets the `<select>` value and clicks Buscar in one script; it reloads the page for every year because the button disappears after an empty search.
- **Legacy `Pdf.aspx` tokens belong to the browser's ASP.NET session.** With cookies captured at sign-in, every `Pdf.aspx` request redirected to `/Paginas/MensajeError.aspx` (130 failures in one run). Reading the browser's cookies for the `Pdf.aspx` URL right before each download fixed it.
- **Some "pagadas" rows have no payment.** For 4 legacy operations (complementarias and superseded normals) `Pdf.aspx` answers an HTML page "La línea de captura no tiene pagos asociados". They are reported as `DownloadFailed` with SAT's visible message.

Smoke runs (2026-12-02/03, FIEL, persona física with actividad empresarial), all PDFs distinct by checksum; spot-checked PDFs carry their own operation number:

- `--start-year 2025 --end-year 2025 --source provisional,annual,informative --document acknowledgement`: 14 provisional + 1 annual (informative failed before the concept fix).
- `--start-year 2024 --end-year 2025 --source informative,legacy-provisional`: 51 PDFs, 0 failed (DIOT 2025: 11 declarations + 11 acuses; legacy 2024: 12 declarations, 12 acuses, 5 paid; the RIF dialog was dismissed automatically).
- Default run (fiscal years 2021–2026, every source and document): provisional 2022–2026 153 PDFs (declaration/acuse/paid counts match the research listings, e.g. 2025: 14/14/9), annual 18, DIOT 40; legacy failed before the `Pdf.aspx` cookie fix.
- `--start-year 2021 --end-year 2023 --source legacy-provisional` after the fix: 126 PDFs; the 4 failures are the "no tiene pagos asociados" rows above.
- After the `DeclarationKind` interface (2026-12-03): `--kind provisional,digital-platforms --start-year 2019 --end-year 2025 --document acknowledgement` delivered 163 acuses, 0 failed (`pstcdypisr` 2022–2025 with obligations, e.g. 2022 `0112`; `ptscdecprov` 2019–2024; `PlaTec` 2020–2025 empty). `--kind provisional --start-year 2025 --end-year 2025 --document payment`: 9 paid declarations tagged `0112, 0161, 0301` (one `0112, 0161`). Earlier runs used the former `--source` flag.

## 10. Not verified

- CIEC login on `login.mat.sat.gob.mx` (anual) and on the OAuth variant of loginda (why the crawler requires FIEL).
- `ptscdecprov` "Consulta por obligación" (`PaginaObligacionesPresentadas.aspx`: `#MainContent_DDLEjercicio`, `#MainContent_DDLImpuesto`, `#MainContent_DDLPeriodoInicial/Final`, `#MainContent_BtnConsultar`; period range limited to one calendar month). Not implemented.
- `RecuperarArchivoObligaciones` (tipo 4) downloads, Plataformas row/download shape (not implemented), DIOT before 2025, annual declarations before 2019 (none for this taxpayer), RIF Mis Cuentas.
- Whether `Buscar` paginates for taxpayers with many complementarias in one year (max observed: 30 rows in one grid, 15 in one JSON response).
- DIOT concepts other than `9006` returned no rows for this taxpayer, so their download URLs follow the page script but have not produced a PDF.
