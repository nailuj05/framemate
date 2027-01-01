# OpenVR C header

`openvr_capi.h` is Valve's generated C API header, unmodified, from
<https://github.com/ValveSoftware/openvr> (`headers/openvr_capi.h`, SDK 2.18.4, commit
`89a78f2224fae83a99334ee87609be92daed17f1`), under the BSD 3-Clause license in
[`LICENSE`](LICENSE).

    sha256  024b12d2ae4fcdc96474120d1ebe4cb80c67e3419f9c3eb45eea3df873865922  openvr_capi.h

`gaze.c` uses it for the layout of SteamVR's function tables. Nothing from OpenVR is linked or
shipped: the helper loads the `libopenvr_api.so` that SteamVR installs on the Frame.
