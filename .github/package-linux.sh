#!/usr/bin/env bash
set -euo pipefail

arch=$(uname -m)
[[ "$TARGET" == "$arch-unknown-linux-gnu" ]]
binary="target/$TARGET/release/mushr"
mkdir dist
out="$PWD/dist/mushr-$VERSION-linux-$arch"
work=$(mktemp -d)
root="$work/root"
install -Dm755 "$binary" "$root/usr/bin/mushr"
install -Dm644 LICENSE "$root/usr/share/doc/mushr/copyright"

mkdir "$root/DEBIAN"
cat > "$root/DEBIAN/control" <<CONTROL
Package: mushr
Version: $VERSION
Architecture: $(dpkg --print-architecture)
Maintainer: evokaz <evokaz@users.noreply.github.com>
Depends: libc6 (>= 2.35), libgcc-s1, libssl3
Description: Terminal client for MUSH, MUD and MUX worlds
CONTROL
dpkg-deb --build --root-owner-group "$root" "$out.deb"
dpkg-deb --extract "$out.deb" "$work/deb"
cmp "$binary" "$work/deb/usr/bin/mushr"

cat > "$work/mushr.spec" <<SPEC
Name: mushr
Version: $VERSION
Release: 1
Summary: Terminal client for MUSH, MUD and MUX worlds
License: GPL-3.0-or-later
%description
%{summary}

%install
install -Dm755 "$root/usr/bin/mushr" %{buildroot}/usr/bin/mushr
install -Dm644 "$root/usr/share/doc/mushr/copyright" %{buildroot}/usr/share/licenses/mushr/LICENSE

%files
/usr/bin/mushr
%license /usr/share/licenses/mushr/LICENSE
SPEC
rpmbuild --define "_topdir $work/rpm" -bb "$work/mushr.spec"
cp "$work/rpm/RPMS/$arch/"*.rpm "$out.rpm"
rpm -qpl "$out.rpm" | grep -Fx /usr/bin/mushr

# Bundle OpenSSL 3 with the terminal launcher. Use the host's CA store.
app="$work/mushr.AppDir"
mkdir "$app"
cp -r "$root/usr" "$app/"
mkdir "$app/usr/lib"
for lib in libssl.so.3 libcrypto.so.3; do
  cp -L "$(gcc -print-file-name="$lib")" "$app/usr/lib/"
done
cp /usr/share/doc/libssl3/copyright "$app/usr/share/doc/mushr/openssl-copyright"
cat > "$app/AppRun" <<'RUN'
#!/bin/sh
export LD_LIBRARY_PATH="$APPDIR/usr/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
exec "$APPDIR/usr/bin/mushr" "$@"
RUN
chmod +x "$app/AppRun"
cat > "$app/mushr.desktop" <<'DESKTOP'
[Desktop Entry]
Type=Application
Name=mushr
Exec=mushr
Icon=mushr
Terminal=true
Categories=Network;
DESKTOP
cat > "$app/mushr.svg" <<'SVG'
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64" width="64" height="64">
  <rect width="64" height="64" rx="12" fill="#162435"/>
  <path d="M12 17l16 15-16 15M33 46h19" fill="none" stroke="#77ebbe" stroke-width="6"/>
</svg>
SVG
ln -s mushr.svg "$app/.DirIcon"

# The continuous release replaces its assets. Verify the digest from GitHub.
curl -fsSL --retry 3 https://api.github.com/repos/AppImage/type2-runtime/releases/tags/continuous > "$work/runtime.json"
asset=$(jq -er --arg name "runtime-$arch" '.assets[] | select(.name == $name)' "$work/runtime.json")
digest=$(jq -er '.digest | select(startswith("sha256:"))' <<< "$asset")
curl -fsSL --retry 3 "$(jq -er .browser_download_url <<< "$asset")" -o "$out.AppImage"
echo "${digest#sha256:}  $out.AppImage" | sha256sum -c -
# The Type 2 runtime supports zlib and zstd, but cannot extract xz.
mksquashfs "$app" "$work/app.squashfs" -noappend -root-owned -comp zstd
cat "$work/app.squashfs" >> "$out.AppImage"
chmod +x "$out.AppImage"
(cd "$work" && "$out.AppImage" --appimage-extract)
cmp "$binary" "$work/squashfs-root/usr/bin/mushr"
