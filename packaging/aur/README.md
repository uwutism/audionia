# Publishing Audionia to AUR

The ready-to-push AUR package lives in `packaging/aur/audionia/`.

## Prerequisites

1. **Make `uwutism/audionia` public** on GitHub so `aur.archlinux.org` users and `makepkg` can download `v0.1.0.tar.gz`.
2. **Generate and register an AUR SSH key** (if you don't have one yet):
   ```bash
   ssh-keygen -t ed25519 -f ~/.ssh/aur -C "audionia-aur"
   ```
   Copy `~/.ssh/aur.pub` into your account settings at https://aur.archlinux.org/account/.
3. Add `~/.ssh/config`:
   ```sshconfig
   Host aur.archlinux.org
     IdentityFile ~/.ssh/aur
     User aur
   ```

## Push to AUR

```bash
git clone ssh://aur@aur.archlinux.org/audionia.git audionia-aur
cd audionia-aur
cp ../packaging/aur/audionia/PKGBUILD ../packaging/aur/audionia/.SRCINFO .
# On Arch Linux, regenerate checksums & .SRCINFO once the repo is public:
# updpkgsums && makepkg --printsrcinfo > .SRCINFO
git add PKGBUILD .SRCINFO
git commit -m "audionia 0.1.0-1: initial import"
git push -u origin master
```

## Install on Arch Linux / Manjaro / EndeavourOS / CachyOS

```bash
yay -S audionia
# or
paru -S audionia
```
