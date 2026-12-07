# sat-cli

Command-line application built on the reusable `sat-crawler`, `sat-parser`, and `sat-mass-download` crates.

Descarga Masiva is exposed as explicit `request`, `list`, `status`, and `download` stages:

```bash
sat-cli mass-download request --start-date 01/01/2025
sat-cli mass-download list
sat-cli mass-download status REQUEST_ID
sat-cli mass-download download REQUEST_ID
sat-cli mass-download request --service retentions --direction received --start-date 01/01/2025
```

It requires saved e.firma/FIEL credentials. `--service cfdi|retentions` (default `cfdi`) selects CFDI or CFDI de Retenciones; the service is saved with each request, so `status` and `download` reuse it. Request records are stored below `~/sat-cli/mass-download/`; ZIP packages are saved before XML extraction so retries do not consume another SAT download. Retention XML is extracted into the RFC document folder's `retentions/` subdirectory, and `sat-cli parse` detects retention documents by their root element.

See the [project documentation](https://github.com/carlosforcss/sat-cli) for installation, configuration, library integration, command details, and storage behavior.
