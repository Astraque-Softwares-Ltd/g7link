# Device marks

Phone makers' logos (shown by the desktop app next to a paired phone) and Linux distributions'
logos (shown by the Android app next to a paired PC, and on the desktop Home card for the PC
itself). Every file is an owner's file, or a Wikimedia Commons copy where marked, copied here byte
for byte from `plans/brand/` and renamed only. Nothing is recoloured, redrawn or trimmed. Credits
and terms are in `TRADEMARKS.md`.

- `marks.json`: the one source for tokens, aliases, files and aspects. `cargo xtask marks`
  generates the tables the apps use from it; `cargo xtask marks --check` checks it.
- `makers/`, `distros/`: `<token>[.wordmark][.dark].svg|png`. A name without `.dark` is the file
  for the light theme, or for both when the manifest names it for both. A theme with no file in
  the manifest (`null`) draws the other theme's file on a neutral plate.
- The Android app's rasters, `android/app/src/main/res/drawable-nodpi/mark_distro_*.webp`, are
  each distribution file (and Tux) rendered once by `tools/marks/render.sh --render <file> <out>
  256`: fitted in 256 x 256 px keeping the aspect, transparent, lossless WebP, through Qt's image
  plugins, the same renderer the desktop app uses at runtime.

To add or replace a file: put the owner's file in `plans/brand/` with a README row, copy it here
unchanged under its token's name, render its raster if it is a distribution's, add it to
`marks.json` and `TRADEMARKS.md`, look at it through `tools/marks/render.sh` on both theme
surfaces beside the file in a browser, then run `cargo xtask marks`.

## Phone makers

| File | Slot, themes | Copied from | Source | Fetched |
|---|---|---|---|---|
| `google.svg` | symbol, light and dark | `plans/brand/makers/google-g.svg` | Commons: https://upload.wikimedia.org/wikipedia/commons/c/c1/Google_%22G%22_logo.svg (original source named by Commons: google.com Google icon (2015)) | 2026-12-14 |
| `samsung.wordmark.png` | wordmark, light | `plans/brand/makers/samsung-wordmark-blue.png` | https://images.samsung.com/is/content/samsung/assets/global/about-us/resource/Samsung_lettermark.zip (inside zip: Blue/Samsung_Orig_Wordmark_BLUE_RGB.png) | 2026-12-14 |
| `samsung.wordmark.dark.png` | wordmark, dark | `plans/brand/makers/samsung-wordmark-white.png` | https://images.samsung.com/is/content/samsung/assets/global/about-us/resource/Samsung_lettermark.zip (inside zip: White/Samsung_Orig_Wordmark_WHITE_RGB.png) | 2026-12-14 |
| `xiaomi.svg` | symbol, light and dark | `plans/brand/makers/xiaomi-logo.svg` | Commons: https://upload.wikimedia.org/wikipedia/commons/a/ae/Xiaomi_logo_%282021-%29.svg (original source named by Commons: https://www.mi.com/global/) | 2026-12-14 |
| `redmi.wordmark.svg` | wordmark, light | `plans/brand/makers/redmi-logo.svg` | Commons: https://upload.wikimedia.org/wikipedia/commons/4/4d/Xiaomi_Redmi_Logo.svg (original source named by Commons: https://mi.com/index.html) | 2026-12-14 |
| `poco.wordmark.svg` | wordmark, light and dark | `plans/brand/makers/poco-logo.svg` | https://i01.appmifile.com/webfile/globalimg/poco/logo.svg | 2026-12-14 |
| `oppo.wordmark.svg` | wordmark, light | `plans/brand/makers/oppo-logo.svg` | Commons: https://upload.wikimedia.org/wikipedia/commons/0/0a/OPPO_LOGO_2019.svg (original source named by Commons: derived from a PNG on Commons; no official source named) | 2026-12-14 |
| `realme.wordmark.svg` | wordmark, light and dark | `plans/brand/makers/realme-logo.svg` | Commons: https://upload.wikimedia.org/wikipedia/commons/a/a2/Realme_logo.svg (original source named by Commons: https://www.realme.com/eu/) | 2026-12-14 |
| `vivo.wordmark.svg` | wordmark, light and dark | `plans/brand/makers/vivo-logo.svg` | Commons: https://upload.wikimedia.org/wikipedia/commons/0/04/Vivo_%28China%29_logo.svg (original source named by Commons: https://vivo.com) | 2026-12-14 |
| `huawei.wordmark.svg` | wordmark (lockup), light | `plans/brand/makers/huawei-logo.svg` | https://consumer.huawei.com/.resources/huawei-cbg-site-lm-basic/webresources/mkt/etc/designs/huawei-cbg-site/clientlib-campaign-v4/common-v4/images/logo.svg | 2026-12-14 |
| `honor.wordmark.svg` | wordmark (lockup), light | `plans/brand/makers/honor-logo-black.svg` | https://www-file.honor.com/content/dam/honor/common/logo/honor-logo-black.svg | 2026-12-14 |
| `motorola.dark.svg` | symbol, dark | `plans/brand/makers/motorola-logo.svg` | https://p4-ofp.static.pub/MOTO/assets/masthead/logo_moto.6676278b2f6d8e48.svg | 2026-12-14 |
| `nokia.wordmark.svg` | wordmark, light | `plans/brand/makers/nokia-wordmark.svg` | Commons: https://upload.wikimedia.org/wikipedia/commons/0/02/Nokia_wordmark.svg (https://commons.wikimedia.org/wiki/File:Nokia_wordmark.svg; author named by Commons: Nokia Corporation; the 1978-2023 wordmark, still the logo of Nokia phones made by HMD) | 2026-12-14 |
| `hmd.wordmark.svg` | wordmark, light | `plans/brand/makers/hmd-logo.svg` | https://www.hmd.com/img/logo-hmd.svg | 2026-12-14 |
| `sony.wordmark.svg` | wordmark, light | `plans/brand/makers/sony-wordmark.svg` | Commons: https://upload.wikimedia.org/wikipedia/commons/c/ca/Sony_logo.svg (original source named by Commons: Sony Group Corporation) | 2026-12-14 |
| `asus.wordmark.svg` | wordmark, light | `plans/brand/makers/asus-logo.svg` | https://www.asus.com/media/img/2017/images/n-logo-asus.svg | 2026-12-14 |
| `nothing.wordmark.svg` | wordmark, light | `plans/brand/makers/nothing-logo.svg` | Commons: https://upload.wikimedia.org/wikipedia/commons/3/30/Nothing.svg (original source named by Commons: own work by Commons uploader from nothing.tech; no official file named) | 2026-12-14 |
| `fairphone.wordmark.dark.svg` | wordmark, dark | `plans/brand/makers/fairphone-logo-2024-white.svg` | https://www.fairphone.com/theme_fairphone/static/src/img/svg/f_logo_1.svg (redirected from https://shop.fairphone.com/theme_fairphone/static/src/img/svg/f_logo_1.svg); the 2024 logo, white | 2026-12-14 |
| `tecno.wordmark.svg` | wordmark, light and dark | `plans/brand/makers/tecno-logo.svg` | Commons: https://upload.wikimedia.org/wikipedia/commons/5/5e/Tecno_Mobile_logo.svg (original source named by Commons: https://www.tecno-mobile.com/) | 2026-12-14 |
| `infinix.wordmark.svg` | wordmark, light | `plans/brand/makers/infinix-logo.svg` | Commons: https://upload.wikimedia.org/wikipedia/commons/e/e0/Infinix_logo.svg (original source named by Commons: https://www.infinixmobility.com/) | 2026-12-14 |
| `itel.wordmark.svg` | wordmark (lockup), light and dark | `plans/brand/makers/itel-logo.svg` | https://www.itel-life.com/fileadmin/assets/img/pub/itel-logo.svg | 2026-12-14 |
| `zte.wordmark.svg` | wordmark, light | `plans/brand/makers/zte-logo.svg` | Commons: https://upload.wikimedia.org/wikipedia/commons/f/f1/ZTE_logo.svg (original source named by Commons: www.zte.com) | 2026-12-14 |
| `nubia.wordmark.svg` | wordmark, light and dark | `plans/brand/makers/nubia-logo.svg` | https://www.nubia.com/content/dam/nubia/global/logo/nubia.svg | 2026-12-14 |
| `lenovo.wordmark.svg` | wordmark, light and dark | `plans/brand/makers/lenovo-logo.svg` | Commons: https://upload.wikimedia.org/wikipedia/commons/b/b8/Lenovo_logo_2015.svg (original source named by Commons: extracted from a Lenovo datasheet PDF) | 2026-12-14 |
| `oneplus.png` | symbol, light and dark | `plans/brand/makers/oneplus-logo-red.png` | https://oasis.opstatics.com/content/dam/oasis/page/vi/OnePlus-brand-assets.zip (inside zip: OnePlus-brand-assets/OnePlus LOGO/Logo/Logo RGB/OnePlus_L_Red_RGB.png), linked from https://www.oneplus.com/uk/brand/asset | 2026-12-14 |
| `iqoo.wordmark.svg` | wordmark, light | `plans/brand/makers/iqoo-logo.svg` | Commons: https://upload.wikimedia.org/wikipedia/commons/a/aa/IQOO_logo.svg (https://commons.wikimedia.org/wiki/File:IQOO_logo.svg; original source named by Commons: https://www.iqoo.com/) | 2026-12-14 |
| `tcl.wordmark.svg` | wordmark, light and dark | `plans/brand/makers/tcl-logo.svg` | Commons: https://upload.wikimedia.org/wikipedia/commons/2/2a/Logo_of_the_TCL_Corporation.svg (https://commons.wikimedia.org/wiki/File:Logo_of_the_TCL_Corporation.svg; original source named by Commons: http://electronics.tcl.com/en/global/home.php) | 2026-12-14 |
| `sharp.wordmark.svg` | wordmark, light and dark | `plans/brand/makers/sharp-logo.svg` | Commons: https://upload.wikimedia.org/wikipedia/commons/c/c8/Logo_of_the_Sharp_Corporation.svg (https://commons.wikimedia.org/wiki/File:Logo_of_the_Sharp_Corporation.svg; original source named by Commons: Sharp Annual Report 2008, PDF) | 2026-12-14 |
| `meizu.wordmark.svg` | wordmark, light and dark | `plans/brand/makers/meizu-logo-blue.svg` | Commons: https://upload.wikimedia.org/wikipedia/commons/f/fa/Meizu_logo_blue.svg (https://commons.wikimedia.org/wiki/File:Meizu_logo_blue.svg; original source named by Commons: own work by Commons uploader from Meizu's official website) | 2026-12-14 |

## Linux distributions

| File | Slot, themes | Copied from | Source | Fetched | Phone raster (rendered by `tools/marks/render.sh`) |
|---|---|---|---|---|---|
| `ubuntu.svg` | symbol, light and dark | `plans/brand/distros/ubuntu-logo-tag.svg` | Ubuntu's own `base-files` package 14ubuntu6.3 (Canonical), installed as `/usr/share/pixmaps/ubuntu-logo.svg`; the file `/etc/os-release` names with `LOGO=ubuntu-logo` | 2026-12-14 | `mark_distro_ubuntu.webp` |
| `debian.svg` | symbol, light | `plans/brand/distros/debian-openlogo.svg` | https://www.debian.org/logos/openlogo-nd.svg | 2026-12-14 | `mark_distro_debian.webp` |
| `fedora.svg` | symbol, light and dark | `plans/brand/distros/fedora-icon.svg` | Commons: https://upload.wikimedia.org/wikipedia/commons/4/41/Fedora_icon_%282021%29.svg (https://commons.wikimedia.org/wiki/File:Fedora_icon_(2021).svg; original source named by Commons: vectorised from https://pagure.io/fedora-logos/blob/master/f/fedora/fedora_logo.svg) | 2026-12-14 | `mark_distro_fedora.webp` |
| `arch.wordmark.svg` | wordmark (lockup), light | `plans/brand/distros/arch-logo-dark.svg` | https://archlinux.org/static/logos/archlinux-logo-dark-scalable.svg | 2026-12-14 | `mark_distro_arch_wordmark.webp` |
| `arch.wordmark.dark.svg` | wordmark (lockup), dark | `plans/brand/distros/arch-logo-light.svg` | https://archlinux.org/static/logos/archlinux-logo-light-scalable.svg | 2026-12-14 | `mark_distro_arch_wordmark_dark.webp` |
| `manjaro.svg` | symbol, light and dark | `plans/brand/distros/manjaro-logo.svg` | https://manjaro.org/logo.svg | 2026-12-14 | `mark_distro_manjaro.webp` |
| `linuxmint.svg` | symbol, light and dark | `plans/brand/distros/mint-symbol.svg` | Commons: https://upload.wikimedia.org/wikipedia/commons/3/3f/Linux_Mint_logo_without_wordmark.svg (original source named by Commons: http://linuxmint-art.org/ official logos) | 2026-12-14 | `mark_distro_linuxmint.webp` |
| `popos.wordmark.svg` | wordmark (lockup), light | `plans/brand/distros/pop-os-logo.svg` | Commons: https://upload.wikimedia.org/wikipedia/commons/c/c5/Pop_OS-Logo-nobg.svg (original source named by Commons: https://pop.system76.com) | 2026-12-14 | `mark_distro_popos_wordmark.webp` |
| `opensuse.svg` | symbol, light and dark | `plans/brand/distros/opensuse-geeko-color.svg` | https://raw.githubusercontent.com/openSUSE/artwork/master/logos/official/geeko-color.svg | 2026-12-14 | `mark_distro_opensuse.webp` |
| `nixos.svg` | symbol, light and dark | `plans/brand/distros/nixos-logomark-color.svg` | https://brand.nixos.org/logos/nixos-logomark-default-flat-recommended.svg | 2026-12-14 | `mark_distro_nixos.webp` |
| `endeavouros.svg` | symbol, light and dark | `plans/brand/distros/endeavouros-symbol.svg` | https://raw.githubusercontent.com/endeavouros-team/branding/main/EndeavourOS-logo-files/endeavouros.svg | 2026-12-14 | `mark_distro_endeavouros.webp` |
| `elementary.svg` | symbol, light | `plans/brand/distros/elementary-logomark.svg` | https://raw.githubusercontent.com/elementary/brand/main/logomark.svg | 2026-12-14 | `mark_distro_elementary.webp` |
| `zorin.svg` | symbol, light and dark | `plans/brand/distros/zorin-logomark.svg` | Commons: https://upload.wikimedia.org/wikipedia/commons/1/14/Zorin_Logomark.svg (original source named by Commons: own work by Commons uploader; no official source named) | 2026-12-14 | `mark_distro_zorin.webp` |
| `kali.svg` | symbol, light | `plans/brand/distros/kali-dragon-black.svg` | https://gitlab.com/kalilinux/documentation/press-pack/-/raw/main/Kali/Logomark/kali-dragon-black.svg | 2026-12-14 | `mark_distro_kali.webp` |
| `kali.dark.svg` | symbol, dark | `plans/brand/distros/kali-dragon-white.svg` | https://gitlab.com/kalilinux/documentation/press-pack/-/raw/main/Kali/Logomark/kali-dragon-white.svg | 2026-12-14 | `mark_distro_kali_dark.webp` |
| `gentoo.wordmark.svg` | wordmark (lockup), light | `plans/brand/distros/gentoo-site-logo.svg` | https://assets.gentoo.org/tyrian/v1/site-logo.svg | 2026-12-14 | `mark_distro_gentoo_wordmark.webp` |
| `void.wordmark.svg` | wordmark (lockup), light | `plans/brand/distros/void-logo.svg` | Commons: https://upload.wikimedia.org/wikipedia/commons/0/02/Void_Linux_logo.svg (original source named by Commons: https://alpha.de.repo.voidlinux.org/logos/ (as named by Commons)) | 2026-12-14 | `mark_distro_void_wordmark.webp` |
| `alpine.wordmark.svg` | wordmark (lockup), light | `plans/brand/distros/alpine-logo.svg` | https://alpinelinux.org/alpinelinux-logo.svg | 2026-12-14 | `mark_distro_alpine_wordmark.webp` |
| `rhel.wordmark.svg` | wordmark (lockup), light | `plans/brand/distros/rhel-logo.svg` | Commons: https://upload.wikimedia.org/wikipedia/commons/a/a2/Red_Hat_Enterprise_Linux_logo.svg (original source named by Commons: vectorised from https://www.redhat.com/en/about/brand/standards/product-logos) | 2026-12-14 | `mark_distro_rhel_wordmark.webp` |
| `centos.svg` | symbol, light and dark | `plans/brand/distros/centos-symbol.svg` | https://www.centos.org/assets/img/centos-symbol.svg | 2026-12-14 | `mark_distro_centos.webp` |
| `rocky.svg` | symbol, light and dark | `plans/brand/distros/rocky-icon.svg` | https://raw.githubusercontent.com/rocky-linux/branding/main/logo/src/icon-primary.svg | 2026-12-14 | `mark_distro_rocky.webp` |
| `almalinux.svg` | symbol, light and dark | `plans/brand/distros/alma-icon.svg` | Commons: https://upload.wikimedia.org/wikipedia/commons/1/13/AlmaLinux_Icon_Logo.svg (original source named by Commons: https://almalinux.org/static/images/icon.svg) | 2026-12-14 | `mark_distro_almalinux.webp` |
| `garuda.wordmark.svg` | wordmark (lockup), light and dark | `plans/brand/distros/garuda-logo.svg` | Commons: https://upload.wikimedia.org/wikipedia/commons/a/a0/Garuda-logo-wikipedia.svg (original source named by Commons: own work by Commons uploader; no official source named) | 2026-12-14 | `mark_distro_garuda_wordmark.webp` |
| `cachyos.svg` | symbol, light and dark | `plans/brand/distros/cachyos-logo.svg` | https://cachyos.org/_astro/logo.DuMERIP6.svg | 2026-12-14 | `mark_distro_cachyos.webp` |
| `nobara.png` | symbol, light and dark | `plans/brand/distros/nobara-icon.png` | https://nobaraproject.org/img/nobara-icon.png | 2026-12-14 | `mark_distro_nobara.webp` |
| `bazzite.svg` | symbol, light and dark | `plans/brand/distros/bazzite-icon.svg` | https://bazzite.gg/content/uploads/2024/02/icon.svg | 2026-12-14 | `mark_distro_bazzite.webp` |
| `kdeneon.svg` | symbol, light and dark | `plans/brand/distros/neon-logo.svg` | https://neon.kde.org/content/neon-logo.svg | 2026-12-14 | `mark_distro_kdeneon.webp` |
| `mxlinux.svg` | symbol, light and dark | `plans/brand/distros/mx-logo.svg` | Commons: https://upload.wikimedia.org/wikipedia/commons/d/d4/MX_Linux_logo.svg (original source named by Commons: https://mxlinux.org/) | 2026-12-14 | `mark_distro_mxlinux.webp` |
| `solus.svg` | symbol, light and dark | `plans/brand/distros/solus-favicon.svg` | https://getsol.us/favicon.svg | 2026-12-14 | `mark_distro_solus.webp` |
| `deepin.wordmark.svg` | wordmark, light and dark | `plans/brand/distros/deepin-wordmark.svg` | https://raw.githubusercontent.com/linuxdeepin/deepin-desktop-base/4e99cc975103d68e16fef733edf78781245d2216/distribution/distribution_logo.svg | 2026-12-14 | `mark_distro_deepin_wordmark.webp` |
| `steamos.wordmark.svg` | wordmark (lockup), light | `plans/brand/distros/steamos-wordmark.svg` | Commons: https://upload.wikimedia.org/wikipedia/commons/5/5a/SteamOS_wordmark.svg (https://commons.wikimedia.org/wiki/File:SteamOS_wordmark.svg; original source named by Commons: vectorised from Valve's Steam brand guidelines PDF) | 2026-12-14 | `mark_distro_steamos_wordmark.webp` |
| `slackware.wordmark.svg` | wordmark, light | `plans/brand/distros/slackware-logo.svg` | Commons: https://upload.wikimedia.org/wikipedia/commons/2/22/Slackware_logo_from_the_official_Slackware_site.svg (https://commons.wikimedia.org/wiki/File:Slackware_logo_from_the_official_Slackware_site.svg; original source named by Commons: http://www.slackware.com/grfx/shared/Slackware_web_logo.svg) | 2026-12-14 | `mark_distro_slackware_wordmark.webp` |
| `tux.png` | symbol, light and dark | `plans/brand/distros/tux.png` | Commons: https://upload.wikimedia.org/wikipedia/commons/a/af/Tux.png (https://commons.wikimedia.org/wiki/File:Tux.png; the original Tux by Larry Ewing, made in The GIMP) | 2026-12-14 | `mark_distro_tux.webp` |
