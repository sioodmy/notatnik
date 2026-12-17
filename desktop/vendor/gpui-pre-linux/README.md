# GPUI Linux clipboard patch

This is the Apache-2.0 `gpui-pre-linux` 0.3.14 crate from crates.io.
The local patch exposes file lists from X11 and Wayland as
`ClipboardEntry::ExternalPaths` and gives file and image payloads precedence
over their text representations on Wayland. Windows gets file lists from the
unmodified GPUI backend.

Remove the Cargo patch and this directory once the GPUI version used by
Sputnik exposes these clipboard entries on Linux.
