# ![PRECISION](https://github.com/PRECISION-RE/branding/releases/latest/download/banner-profile.png)

PRECISION is a reverse engineering platform written in Rust.  
Each project keeps the input, analysis results, and analyst decisions together under version control.  
The current preview focuses on static analysis of 32-bit Windows PE files.

- Inspect sections and imports.
- Disassemble code and explore functions and references.
- Search strings in a stored analysis report.
- Access the same project from the CLI and the Model Context Protocol (MCP) server.

## Build from source

Use Rust 1.101 or later.  
The build currently requires SSH access to the private dependencies in the [workspace manifest](rust/Cargo.toml).

```sh
cd rust
cargo build --release -p precision
```

By default, Cargo writes the executable to `rust/target/release/`.

## First analysis

Put the `precision` executable on your `PATH` and configure your Git author identity.  
If you sign Git commits, make sure your signing key is available.

Start in a directory containing `sample.exe` and use a new directory named `demo` for the project.  
Run the commands below in order.

In scripts, add `--output json` and check the exit code even if a command prints a result.  
Saving the project checkpoint can still fail after output appears.

### Create the project

```powershell
precision --project demo init
```

### Import the executable

```powershell
precision --project demo load --path sample.exe
```

> Replace `<id>` in the following commands with the SHA-256 value from the `input` field.

### List sections and address ranges

```powershell
precision --project demo sections --input <id>
```

### Run static analysis

```powershell
precision --project demo analyze-static --input <id> --view summary
```

> The summary includes the identifier of the stored report.

### Search the stored report

```powershell
precision --project demo search-strings --input <id> --literal error
```

> This command searches the report for strings containing `error` without running the analysis again.

## License

PRECISION is licensed under the [MIT License](LICENSE).  
The [vendored validation schema](proto/buf/validate/validate.proto) retains its [Apache 2.0 license](proto/buf/validate/LICENSE).
