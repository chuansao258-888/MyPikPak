# Third-Party Notices

## libmpv (`libmpv-2.dll`)

- **Component**: mpv (`libmpv-2.dll`, x86_64 LGPL build)
- **License**: mpv itself LGPL-2.1-or-later (`LGPL-2.1.txt`). The file as a whole LGPL-3.0-or-later (`LGPL-3.0.txt`, which refers to `GPL-3.0.txt`), because the FFmpeg inside it is built with `--enable-version3`. The full texts are next to this file.
- **Contains**: FFmpeg (commit `2e805fa82`, https://github.com/FFmpeg/FFmpeg) and further libraries, linked statically, each under its own licence, among them libass, libplacebo, libbluray, libarchive, LuaJIT, OpenSSL, FriBidi, HarfBuzz, FreeType, fontconfig and dav1d. The build repository lists all of them with their sources (`compile-lgpl-libmpv.patch` and the package files it changes).
- **Upstream Source**: https://github.com/mpv-player/mpv (commit `af4a2cd749`)
- **Build Repository**: https://github.com/zhongfly/mpv-winbuild (release `2026-12-24-af4a2cd749`, https://github.com/zhongfly/mpv-winbuild/releases/tag/2026-12-24-af4a2cd749)
- **Archive**: `mpv-dev-lgpl-x86_64-20261224-git-af4a2cd749.7z`
- **DLL SHA-256**: `f68c93abb41042753aab031d1f3912ce8da6c23f3f40201e4cba1568ebfb374b`

The library is shipped unchanged as a separate file. You may replace it with your own build of the same interface, but the application checks the SHA-256 above, so rebuild the application with the new value. The application is free software (GPL-2.0-or-later) and its source code is public, https://github.com/chuansao258-888/MyPikPak. The source code of mpv and FFmpeg is available from their repositories at the commits named above, the build scripts and patches from the build repository at the release named above.
