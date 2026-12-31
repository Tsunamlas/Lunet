# Lunet 0.7.12 for Windows 11 x64

This is a modified version of [Smooth 0.6.0](https://github.com/fursonek/smooth/tree/f8599a83c7216d11eca02cb884f4af203839281f). See README.md for the modification notice and LICENSE for the GNU GPL version 3. Copyright notices and separately licensed components are retained.

## Build on Windows x64

Use the Rust MSVC toolchain with the Windows SDK. Work from the extracted source root. The first build may fetch the dependencies in Cargo.lock. No signing key, user profile or installed copy of Lunet is required.

* Run `cargo test --locked --workspace` to check the workspace.
* Run `cargo rustc --release --locked --target-dir ./target -p lunet-shell --bin lunet -- -C target-feature=+crt-static`. Copy `target/release/lunet.exe` to `Lunet.exe` before building another variant.
* Place the [release](https://github.com/Tsunamlas/Lunet/releases/tag/v0.7.12) `Lunet-Portable.exe` in this source folder, or supply the matching `cb-tools.tar.xz` directly. Run `.\portable.ps1` from PowerShell to generate `Lunet-Portable-rebuilt.exe`. The script extracts the matching `cb-tools.tar.xz` from the release. It contains the separate CodeBurn helper, Node runtime and their notices. This is a standard tar archive compressed with XZ and the x86 BCJ filter. The portable variant includes a streaming XZ decoder and only needs the built-in Windows tar command for ordinary, uncompressed archives. The build script checks the bundled archive with SHA-256.
* Both editions report version 0.7.12. Fresh installations use lunet.exe. The legacy update ID and data folder names remain supported.

The diagnostic round-trip test is under `cfg(test)`. Its sample values are artificial. No user diagnostics or personal configuration files are included. The optional offline report viewer is separate from the Windows program.

## Optional Windows publisher signing

Stage fresh copies of `Lunet.exe` and `Lunet-Portable.exe` in `out`. With Windows SDK SignTool and a publicly trusted code signing certificate in `CurrentUser\My`, set `$thumbprint` to its 40 hexadecimal digits and run `.\sign-windows.ps1 -Directory .\out -CertificateThumbprint $thumbprint`.

The script signs both files in place with SHA-256, requests a [Microsoft RFC 3161 timestamp](https://learn.microsoft.com/en-us/azure/artifact-signing/how-to-signing-integrations) and verifies both publisher signatures. On failure, start again with fresh copies. Generate checksums and sign the updater manifests **only after successful verification**, using the exact signed files. New builds can still trigger [SmartScreen reputation checks](https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/smartscreen-reputation).

