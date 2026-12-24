# wimp-agent

Runs programs on your own computer for pages in the browser: LilyPond to
engrave a score, nmap to look around your network, your printer.

## Why it is needed

A page in the browser cannot start programs, and that is good. Some
applications need one all the same. The other ways are to run it on a
server, which then sees your data, or to do without. With wimp-agent the
program runs here, and what goes in and comes out stays between the page
and your computer.

    page in your browser  <- 127.0.0.1:7171 ->  wimp-agent  ->  program

## What it does

- It starts when you log in and listens on `127.0.0.1`, which only this
  computer reaches. It opens no connections of its own.
- When a page wants a program for the first time, a window says which
  page, which program, what for and what the program gets to see. Without
  your Allow nothing runs. Your browser asks once, too, whether the page
  may reach your computer.
- It runs only programs it has a rule for, and only in the ways the rule
  says. LilyPond gets a sandbox (bubblewrap): the files the page sent, no
  home directory, no network. nmap and the printer cannot do their work
  in there, so their arguments have to fit the rule exactly.
- wimp-agent in your computer's menu (`wimp-agent --show`) shows what is
  installed and what you allowed, and takes it back.

## What it cannot do for you

- What a program returns goes to the page. A page you do not trust
  should not get it, so allow only pages you trust: whoever controls that
  page can run the program from then on, whenever you have it open.
- Programs running under your own account could answer the window, or
  change the files below. wimp-agent protects you from pages, not from
  those.
- Another user of this computer who listens on port 7171 before
  wimp-agent does could pass for it the first time a page asks. Once you
  allowed something, page and agent know each other by a key.

## What it needs

| | |
|---|---|
| bubblewrap | the sandbox; without it nothing sandboxed runs |
| LilyPond, nmap, CUPS (`lp`) | only for what they do; the packages recommend them |
| a desktop, X11 or Wayland | for the window that asks |

Ubuntu since 24.04 lets a program make a sandbox only if an AppArmor
profile says so. The .deb brings one, for wimp-agent alone
(`/etc/apparmor.d/wimp-agent`), and removes it again.

Linux only: there is no such sandbox for Windows and macOS yet.

## Files

In `~/.config/wimp`:

| | |
|---|---|
| `agent` | your own rules; optional |
| `agent.allowed` | what you allowed, a line each; deleting one takes it back |
| `agent.key` | the agent's secret; without it all pages are asked for again |

Removing the package leaves these three.

## Without a package

The program alone installs itself for you, without administrator rights:

    chmod +x wimp-agent-amd64
    ./wimp-agent-amd64 --install

It goes to `~/.local/bin/wimp-agent`, starts now and from
`~/.config/autostart` whenever you log in, and is in the menu.
`wimp-agent --uninstall` takes all of that out again and leaves the three
files above. The AppArmor profile is for `/usr/bin/wimp-agent` only, so
on Ubuntu 24.04 and later LilyPond's sandbox needs the .deb; `--install`
says so where it applies.

## More programs

`wimp-agent --rules` prints the rules that come with it. Your own go into
`~/.config/wimp/agent` and count at once:

```ini
[objdump]
why = to disassemble a program
run = sandboxed

[nmap]
why = to find the devices on your network
does = it contacts the addresses this page names.
run = direct
command = nmap --privileged
call = -oX - -sn {targets}
call = -oX - -sV [-6] {targets}
```

- `run = sandboxed`: any arguments, but it sees only what the page sent.
  For everything that works on files, and a must for what runs code in
  them.
- `run = direct`: as if you had started it, so only with arguments that
  fit a `call` line. `{file}` is a file the page sent, `{targets}` one or
  more addresses, networks or host names, `[word]` may be missing.
- `run = never`: not at all, whatever other rules say.
- `command`: what to run, if it is not the section's name.
- `title`, `why`, `does`: for the window.

An application's package brings its rules as
`/usr/share/wimp/agent.d/<application>` (`wimp/agent.d` in any of
`XDG_DATA_DIRS`). A section replaces one of the same name; yours come
last.
