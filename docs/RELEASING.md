# Releasing Review

This is the proposed release process, not a list of currently supported downloads. The existing [release workflow](../.github/workflows/release.yml) builds macOS and Windows ZIPs and, on a `v*` tag, creates a draft release (a prerelease when the tag has a dash) that someone publishes by hand. It does not yet build Linux packages, signed Windows installers, or notarized macOS images. **Do not push a release tag merely to test packaging.** Use the manual workflow or build locally first.

## Distribution targets

| Target | First release asset | Install path |
| --- | --- | --- |
| Windows x64 | Signed, timestamped `Review-Setup-x64.exe` built with Inno Setup | Double-click, then launch from Start. Install per-user by default; provide an uninstall entry. |
| macOS arm64 and x86_64 | Separate Developer ID–signed, notarized and stapled `.dmg` files | Drag Review into Applications. |
| Arch Linux x86_64 | Native `.pkg.tar.zst`, built in a clean Arch environment | `sudo pacman -U ./<package-file>`, or use an AUR helper after a binary recipe is published. |
| Other Linux x86_64 | AppImage for a documented distro baseline, after Arch is verified | Download and launch. Build separately on the oldest distro baseline we intend to support; don't reuse an Arch-linked binary and assume compatibility. |

Rust is a build dependency. Runtime users need Git for local reviews, `gh` for GitHub reviews, and an ACP agent only if they want AI features. On Windows, support `Review-Setup-x64.exe /VERYSILENT /SUPPRESSMSGBOXES /NORESTART`; WinGet can reuse the installer later. Keep drafts and settings outside the install directory. Use the install channel to deliver updates initially; no in-app updater is needed.

## Release checklist

1. Align the workspace, package and installer versions. Build from one commit with `cargo build --locked --release -p ui`. First run the workflow manually to produce test artifacts without publishing.
2. Install the actual packages on clean systems without Rust. Test install, launch from the OS launcher, local review, GitHub sign-in, upgrade with a saved draft, and uninstall where applicable. Verify both Mac architectures before claiming support. Test native Wayland and X11 on Arch; a compile check or a WSLg run is not equivalent to native desktop validation.
3. Replace automatic publication with a draft gate before pushing a release tag. With maintainer access to the repo, tag the approved commit (e.g. `v0.1.0-beta.1`). Have CI create a release with `gh release create --draft --verify-tag` and the final assets. Generate SHA-256 checksums **after** signing and packaging. The release job also attests every asset with `actions/attest-build-provenance` (needs `id-token: write` and `attestations: write`), so `gh attestation verify <file> --repo <owner>/<repo>` works; pin that action to a commit SHA before the first public release. Verify signatures and download the draft assets before publishing. Mark beta builds as prereleases.
4. After publication, update the AUR recipe to point to the exact versioned asset and its checksum; regenerate `.SRCINFO` with `makepkg --printsrcinfo > .SRCINFO`. Check name availability before claiming `review-tool-bin`. The AUR hosts the recipe, not the binary. Use a versioned upstream binary archive as the recipe input; install its files with the recipe rather than nesting one `pacman` installation inside another. Include a `.desktop` launcher, icon, license and declared runtime dependencies in the Arch package.

References: [GitHub draft releases](https://cli.github.com/manual/gh_release_create), [Inno Setup CLI](https://jrsoftware.org/ishelp/topic_setupcmdline.htm), [Windows SignTool](https://learn.microsoft.com/en-us/windows/win32/seccrypto/signtool), [Apple notarization](https://developer.apple.com/documentation/security/notarizing-macos-software-before-distribution), [AUR submission](https://wiki.archlinux.org/title/AUR_submission_guidelines), [clean Arch builds](https://wiki.archlinux.org/title/DeveloperWiki:Building_in_a_clean_chroot).

## Arch development from Windows

Use the [official Arch WSL image](https://wiki.archlinux.org/title/Install_Arch_Linux_on_WSL) on WSL2. In PowerShell:

```powershell
wsl --update
wsl --install -d archlinux
wsl -d archlinux
```

The image may start as root. Follow the ArchWiki's default-user instructions to create a normal user with sudo access before building; `makepkg` must not run as root. In the Arch shell, a starting set of development dependencies is:

```bash
sudo pacman -Syu --needed base-devel clang cmake git github-cli rust rsync \
  alsa-lib fontconfig wayland libx11 libxcb libxkbcommon libxkbcommon-x11 \
  openssl zstd vulkan-icd-loader vulkan-dzn
```

Keep the working copy and `target` directory under your Linux home, not `/mnt/c`. Clone normally for upstream work; to test unpushed Windows changes, copy the checkout into a fresh Linux directory with `rsync -a --exclude=target --exclude=.git /mnt/c/Users/<user>/review-tool/ ~/review-tool/` (substitute the actual Windows username). This copies source files but not Git history. Then:

```bash
cd ~/review-tool
cargo build --locked -p ui

env -u DISPLAY -u ZED_HEADLESS ./target/debug/review --demo
env -u WAYLAND_DISPLAY -u WAYLAND_SOCKET -u ZED_HEADLESS ./target/debug/review --demo
```

Close the first window before running the second. The first uses WSLg Wayland; the second uses XWayland. Check for a visible window, navigation, scrolling, and clipboard. WSLg is convenient for development, but use a native Arch desktop or a VM with working graphics for release acceptance, including launcher and file-picker integration. Use a clean Arch build environment to confirm package dependencies before publishing.
