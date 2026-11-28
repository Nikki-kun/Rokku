#!/bin/sh
set -eu
export LC_ALL=C

PACKAGE_ARCH=$1
PACKAGE_RELEASE=$2
case "$PACKAGE_ARCH" in
    amd64) rpm_arch=x86_64 ;;
    arm64) rpm_arch=aarch64 ;;
    *) printf 'Unsupported architecture: %s\n' "$PACKAGE_ARCH" >&2; exit 1 ;;
esac
if ! printf '%s\n' "$PACKAGE_RELEASE" | grep -Eq '^[1-9][0-9]*$'; then
    printf 'PACKAGE_RELEASE must be a positive integer\n' >&2
    exit 1
fi

PACKAGE_VERSION=$(sed 's/.*@//' pkgid)
test "$PACKAGE_VERSION" != "$(cat pkgid)"
export PACKAGE_ARCH PACKAGE_RELEASE PACKAGE_VERSION

desktop-file-validate rokku.desktop

# Discover linked dependencies and include the X11 and Vulkan runtime loaders.
mkdir -p debian/rokku/usr/bin /out/deb /out/rpm
ln ./rokku debian/rokku/usr/bin/rokku
printf 'Source: rokku\n\nPackage: rokku\nArchitecture: any\n' > debian/control
deb_depends=$(dpkg-shlibdeps -O -edebian/rokku/usr/bin/rokku)
rpm_depends=$(/usr/lib/rpm/elfdeps --requires ./rokku)
test -n "$deb_depends"
test -n "$rpm_depends"

cp nfpm.yaml package.yaml
{
    printf '\noverrides:\n  deb:\n    depends:\n'
    printf '%s\n' "${deb_depends#shlibs:Depends=}" | sed 's/, /\n/g' | sed 's/^/      - /'
    printf '      - libx11-xcb1\n      - libxkbcommon-x11-0\n      - libvulkan1\n'
    printf '  rpm:\n    depends:\n'
    printf '%s\n' "$rpm_depends" | sed 's/^/      - /'
    printf '      - libX11-xcb\n      - libxkbcommon-x11\n      - vulkan-loader\n'
} >> package.yaml

nfpm package --config package.yaml --packager deb --target /out/deb/
nfpm package --config package.yaml --packager rpm --target /out/rpm/

test "$(dpkg-deb --field /out/deb/*.deb Architecture)" = "$PACKAGE_ARCH"
test "$(rpm -qp --queryformat '%{ARCH}' /out/rpm/*.rpm)" = "$rpm_arch"
rpm -K --nosignature /out/rpm/*.rpm

for package in /out/deb/*.deb /out/rpm/*.rpm; do
    (
        cd "${package%/*}"
        file=${package##*/}
        sha256sum -- "$file" > "$file.sha256"
        sha256sum --check "$file.sha256"
    )
done
