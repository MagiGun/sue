# Package upgrade order

Sue's planned public label 0.0.9 sorts below 0.0.83 in a numeric
comparison. The single pair in `package-version.txt` gives the public
version first and its package version second. Keep the pair when changing
the public version later. Other release labels keep their numbers.

| Sue, tag without v, download names | Package version | Android versionCode |
| --- | --- | --- |
| 0.0.83 | 0.0.83 | 83 |
| 0.0.9 | 0.0.90 | 90 |
| 0.0.91 | 0.0.91 | 91 |
| 0.1.0 | 0.1.0 | 100 |

**0.0.90 is reserved.** Using it as a second public label would repeat
the installer versions for 0.0.9. The package helpers reject it, including
development builds of it. Later releases must advance beyond the previous
package version. The helpers do not consult past releases. Android uses
two decimal places each for minor and patch, so advance the minor version
after patch 99. Development builds share a numeric code with their base
version and have no independent upgrade order.

The MSI and setup bundle use the same three fields. Windows, winget and
Scoop can therefore display 0.0.90 for Sue 0.0.9. Debian, RPM and Arch
use that number as well. The Arch tarball, source directory, download
links and AppStream text retain the public label. Apple bundles use the
package version in `CFBundleVersion` and the public label in
`CFBundleShortVersionString`. Android keeps the public `versionName`.
An Android update also requires the same signing identity as the
installed copy. The trial keeps its own application id and key.

The Bash, PowerShell and Python helpers read the same pair so each build
uses tools already available there. Run
`python -B packaging/test_package_version.py -v` to check the order and
the mocked Android cache behavior. The shell tests skip unavailable
interpreters. These tests cover metadata only. They do not install an
upgrade, verify signatures or establish store acceptance.

Sue's own update check still uses publication and build times when
available. If either date is missing, the new checker falls back to
the same package order as the installers. Already installed versions
without both dates may miss the public 0.0.9 label.

## Checking the whole download folder

Run `python -B packaging/check_dist.py dist v0.0.9` on a flat staging
directory after preparing the Scoop manifest and checksums. Substitute
the intended tag as needed. The check expects all 34 payload files plus
`SHA256SUMS.txt`. It includes FreeBSD, RISC-V, iOS, Arch and Flatpak
even when the workflow can continue without them. WinGet manifests
and the browser build have their own delivery paths.

It reads regular files and selected archive listings without running the
packages. It checks presence, nonempty files, checksum coverage and
values, Android library names and Windows portable and Scoop entries.
Run `python -B packaging/test_check_dist.py` for the synthetic fixtures.

Keep distribution and trial builds separate. Before publishing, verify
the signing certificate against the installed production version, check
real upgrades on supported devices and review the complete staged file
list. A temporary Android key cannot update an installation signed with
a different key. The offline file check cannot establish any of this.
