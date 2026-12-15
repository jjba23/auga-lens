// auga-lens -- a magnifier, colour picker, key HUD and OSD for Wayland desktops
//
// SPDX-License-Identifier: MIT
// Copyright © 2026 Josep Bigorra <jjbigorra@gmail.com>

//! The screen, frozen for a moment so a lens can look at it closely.
//!
//! Wayland gives a client no way to read pixels it did not draw; the protocol
//! that does — `wlr-screencopy` — belongs to the compositor, and the program a
//! wlroots session already has for it is `grim`.  So a capture here is one
//! `grim` run that writes a PNG to stdout, decoded by gdk-pixbuf into a
//! [`Frame`]; a session without `grim` names its own program with
//! `#:capture-command`, which must write a PNG to stdout like `grim` does.
//!
//! The lens, the zoom and the picker all take one frame when they open and pan
//! around it: a magnifier that recaptured per motion event would be a video
//! stream of the screen, not a magnifying glass.

use gtk::cairo;
use gtk::gdk_pixbuf::Pixbuf;
use gtk::gio;
use gtk::glib;
use gtk4 as gtk;

use crate::colour::Colour;

/// One captured output, as the capture program painted it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub width: i32,
    pub height: i32,
    channels: usize,
    rowstride: usize,
    pixels: Vec<u8>,
}

impl Frame {
    /// A frame from raw pixels, for a caller that decoded them itself.
    pub fn from_pixels(
        width: i32,
        height: i32,
        channels: usize,
        rowstride: usize,
        pixels: Vec<u8>,
    ) -> Self {
        Self {
            width,
            height,
            channels,
            rowstride,
            pixels,
        }
    }

    /// The colour at one pixel of the capture, or `None` outside it or for a
    /// capture with fewer than three channels.
    pub fn sample(&self, x: i32, y: i32) -> Option<Colour> {
        if x < 0 || y < 0 || x >= self.width || y >= self.height || self.channels < 3 {
            return None;
        }

        let offset = y as usize * self.rowstride + x as usize * self.channels;
        let pixel = self.pixels.get(offset..offset + 3)?;

        Some(Colour::new(pixel[0], pixel[1], pixel[2]))
    }

    /// The capture as a Cairo surface the lens can scale and clip.
    ///
    /// Cairo's `ARGB32` is native-endian with premultiplied alpha; the capture
    /// is opaque, so the alpha byte is 255 and premultiplication is a no-op.
    pub fn to_cairo(&self) -> Result<cairo::ImageSurface, String> {
        let width = self.width.max(0) as usize;
        let height = self.height.max(0) as usize;
        let stride = width * 4;
        let mut data = vec![0u8; stride * height];

        for y in 0..height {
            for x in 0..width {
                let Some(colour) = self.sample(x as i32, y as i32) else {
                    continue;
                };
                let target = y * stride + x * 4;

                #[cfg(target_endian = "little")]
                {
                    data[target] = colour.blue;
                    data[target + 1] = colour.green;
                    data[target + 2] = colour.red;
                    data[target + 3] = 255;
                }

                #[cfg(target_endian = "big")]
                {
                    data[target] = 255;
                    data[target + 1] = colour.red;
                    data[target + 2] = colour.green;
                    data[target + 3] = colour.blue;
                }
            }
        }

        cairo::ImageSurface::create_for_data(
            data,
            cairo::Format::ARgb32,
            width as i32,
            height as i32,
            stride as i32,
        )
        .map_err(|error| format!("could not build a surface from the capture: {error}"))
    }
}

/// Take one capture of the output `connector` names (or the whole layout when
/// it names none).
///
/// With `command` set, that program is run instead and must write a PNG to
/// stdout; without it `grim` is asked for the same output.  A capture that
/// fails says which program failed and why, because "no picture" is the one
/// error a user cannot diagnose from the window that did not open.
pub fn capture(connector: Option<&str>, command: Option<&str>) -> Result<Frame, String> {
    let (program, arguments) = match command {
        Some(command) => {
            let mut words = command.split_whitespace();
            let program = words
                .next()
                .filter(|word| !word.is_empty())
                .ok_or_else(|| "the capture command names no program".to_owned())?;

            (
                program.to_owned(),
                words.map(str::to_owned).collect::<Vec<String>>(),
            )
        }
        None => {
            let mut arguments: Vec<String> = Vec::new();

            if let Some(connector) = connector.filter(|name| !name.trim().is_empty()) {
                arguments.push("-o".to_owned());
                arguments.push(connector.trim().to_owned());
            }

            arguments.push("-".to_owned());

            ("grim".to_owned(), arguments)
        }
    };

    let output = std::process::Command::new(&program)
        .args(&arguments)
        .output()
        .map_err(|error| match error.kind() {
            std::io::ErrorKind::NotFound => format!(
                "no capture program found: '{program}' is not installed \
                 (install grim, or name one with #:capture-command)"
            ),
            _ => format!("could not run '{program}': {error}"),
        })?;

    if !output.status.success() {
        let reason = String::from_utf8_lossy(&output.stderr);

        return Err(format!(
            "'{program}' could not capture the screen: {}",
            reason.trim()
        ));
    }

    if output.stdout.is_empty() {
        return Err(format!("'{program}' wrote no picture"));
    }

    decode(&output.stdout)
}

/// Decode a PNG into a frame.  Kept public so the capture can be tested
/// without a compositor: a test hands it the bytes `grim` would have written.
pub fn decode(png: &[u8]) -> Result<Frame, String> {
    let bytes = glib::Bytes::from(png);
    let stream = gio::MemoryInputStream::from_bytes(&bytes);
    let pixbuf = Pixbuf::from_stream(&stream, None::<&gio::Cancellable>)
        .map_err(|error| format!("could not decode the capture: {error}"))?;
    let pixel_bytes = pixbuf
        .pixel_bytes()
        .ok_or_else(|| "the capture has no pixel data".to_owned())?;

    Ok(Frame::from_pixels(
        pixbuf.width(),
        pixbuf.height(),
        usize::try_from(pixbuf.n_channels().max(0)).unwrap_or(0),
        usize::try_from(pixbuf.rowstride().max(0)).unwrap_or(0),
        pixel_bytes.as_ref().to_vec(),
    ))
}

#[cfg(test)]
mod tests {
    use super::Frame;
    use crate::colour::Colour;

    #[test]
    fn a_frame_answers_the_colour_under_any_pixel_of_it() {
        // Two pixels of RGB, with the second row padded by a two-byte
        // rowstride gap the way a decoder leaves one.
        let rowstride = 8;
        let mut pixels = vec![0u8; rowstride * 2];

        pixels[0..3].copy_from_slice(&[255, 0, 0]);
        pixels[3..6].copy_from_slice(&[0, 255, 0]);
        pixels[rowstride..rowstride + 3].copy_from_slice(&[0, 0, 255]);

        let frame = Frame::from_pixels(2, 2, 3, rowstride, pixels);

        assert_eq!(frame.sample(0, 0), Some(Colour::new(255, 0, 0)));
        assert_eq!(frame.sample(1, 0), Some(Colour::new(0, 255, 0)));
        assert_eq!(frame.sample(0, 1), Some(Colour::new(0, 0, 255)));
        assert_eq!(frame.sample(2, 0), None);
        assert_eq!(frame.sample(0, 2), None);
        assert_eq!(frame.sample(-1, 0), None);
    }

    #[test]
    fn a_frame_becomes_a_cairo_surface_of_the_same_size() {
        let frame = Frame::from_pixels(2, 1, 4, 8, vec![10, 20, 30, 255, 40, 50, 60, 255]);
        let surface = frame.to_cairo().expect("the surface is built");

        assert_eq!(surface.width(), 2);
        assert_eq!(surface.height(), 1);
    }

    #[test]
    fn a_capture_with_a_short_row_is_still_safe_to_sample() {
        // A malformed frame whose rowstride promises more than it carries
        // answers nothing rather than reading past the bytes it owns.
        let frame = Frame::from_pixels(4, 1, 3, 12, vec![1, 2, 3]);

        assert_eq!(frame.sample(0, 0), Some(Colour::new(1, 2, 3)));
        assert_eq!(frame.sample(3, 0), None);
    }
}
