# Privacy

> A draft, to be read and completed by whoever publishes Farloop: it needs the name and
> contact of the person or company that runs the relay and publishes the apps, and a
> check against what the app stores ask for.

Farloop has no accounts and no analytics. The apps send their author nothing but the
sealed messages that pass through the relay, when you use Farloop's relay, which is the
default. What a relay can see is listed below. You can use a relay of your own or a
tunnel instead, and then nothing reaches the author at all.

## What stays on your devices

- **On the computer:** the keys of the pairing, your settings, and a log of sign-ins that
  names the site and the program and never holds a URL.
- **On the phone:** the keys of the pairing, and a list of recent sign-ins (site, command
  name, computer, result, time) that you can clear. No URL is stored.

## What travels, and who can see it

- **Between your computer and your phone:** the address of the sign-in page, and the
  `localhost` address the page ends on. Both are sealed so that only your two devices
  can read them.
- **The relay** between them holds those sealed messages for at most ten minutes. It can
  see a mailbox number, the size and time of a message, and your devices' IP addresses.
  It keeps one thing on disk: which push token belongs to which mailbox number.
- **Apple or Google**, when push is on, receive your phone's push token and a message
  that says only "open Farloop".
- **With a tunnel instead of a relay**, the tunnel's operator (Cloudflare, by default)
  sees what a relay would see.
- **The site you sign in to** sees your phone's browser, as with any sign-in.

## Who runs the relay

[Name and contact of the operator of the default relay.]

Farloop's relay is at `relay.farloop.dev`. It runs on one machine at Fly.io, in Paris,
France. Fly.io ends the encrypted connection in front of the relay, so it can see what
the relay sees: the sealed messages, never what is in them. It is what the apps use
unless you choose otherwise. You can run your own relay and name it in Settings, or use none and connect
through a tunnel from your computer.
