# sat-cli

Command-line application built on the reusable `sat-crawler`, `sat-cfdi`, and `sat-mass-download` crates.

Descarga Masiva is exposed as explicit `request`, `list`, `status`, and `download` stages:

```bash
sat-cli mass-download request --start-date 01/01/2025
sat-cli mass-download list
sat-cli mass-download status REQUEST_ID
sat-cli mass-download download REQUEST_ID
```

It requires saved e.firma/FIEL credentials. Request records are stored below `~/sat-cli/mass-download/`; ZIP packages are saved before XML extraction so retries do not consume another SAT download.

See the [project documentation](https://github.com/carlosforcss/sat-cli) for installation, configuration, library integration, command details, and storage behavior.
