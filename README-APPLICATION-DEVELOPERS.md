# Tips for application developers

## Introduction

Please note: This document is a work in progress and will be expanded over time to include details
about how to make accessible applications using AccessKit.

## Other Resources

Many accessible technologies have their own tips for application developers.  See:

* [Apple's accesibility HIG](https://developer.apple.com/design/human-interface-guidelines/accessibility)

## Using screen readers

The best way to test applications for accessibility is with a screen reader.  Here are some key commands to know:

### macOS

* Turn VoiceOver on or off with `Command + F5`  (Some Macs require `Command + Function + F5`.  If your Mac or Magic Keyboard has Touch ID, press and hold the Command key while you quickly press Touch ID three times.)
* Move the VoiceOver cursor with `Control + Option + Arrow keys`, or by clicking with the mouse.
* Perform the default action with `Control + Option + Space`.
* Access a menu with `Control + Option + H + H` (pressing the H key twice).  This provides a menu of all commands including developer ones.
* More commands [here](https://support.apple.com/guide/voiceover/general-commands-cpvokys01/mac).

## Using accessibility inspectors

Accessibility inspectors provide a convenient way to inspect your accessibility tree.  However, they can be very
misleading in terms of how screen reader users experience an application.

### macOS

on macOS you can use the Accessibility Inspector, which is part of Xcode.  See the documentation at [Apple's developer site](https://developer.apple.com/documentation/accessibility/accessibility-inspector).

Accessibilty Inspector provides GUI buttons for navigation through the application and visually displays properties.  It includes
some auditing tools to look for common issues in your application.

The macOS tooling is of reasonably high quality for common tasks but does not always surface issues that are important
for screen reader users.

## About virtualization

Many developers use virtualization to test their software on other platforms.  However, using virtualization to test accessibility
has some unique challenges.

### Input

Popular virtualization software interferes with the keyboard shortcuts used with screen readers.  This can cause
screen readers to seemingly not respond, or respond incorrectly or inconsistently to keyboard commands.

One workaround is to mount a keyboard for the exclusive use of the guest.  (A full-size keyboard is recommended since
screen readers use many keys.)  This feature is disabled by default in VMWare; to enable it, append the following
to the vmx file:

```angular2html
usb.generic.allowHID = "TRUE"
usb.generic.allowLastHID = "TRUE"
```