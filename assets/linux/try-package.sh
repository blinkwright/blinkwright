#!/bin/sh
# Tries the package in a clean Ubuntu, which has none of the libraries that a
# computer for development has. The workflow for releases runs it in a container.
set -eu
package=/package/Blinkwright-linux-x64.deb
export DEBIAN_FRONTEND=noninteractive
apt-get update -qq
apt-get install -y -qq "$package" xvfb desktop-file-utils > /dev/null

blinkwright --version
desktop-file-validate /usr/share/applications/com.blinkwright.app.desktop
test -f /usr/lib/udev/rules.d/70-blinkwright-probes.rules
! ldd /usr/bin/blinkwright /usr/bin/blinkwright-gui | grep "not found"

# The window has to stay open. `timeout` ends it with 124.
code=0
HOME=$(mktemp -d) timeout 20 xvfb-run -a blinkwright-gui --welcome > /tmp/window.log 2>&1 || code=$?
cat /tmp/window.log
test "$code" = 124

apt-get remove -y -qq blinkwright > /dev/null
! command -v blinkwright
test ! -e /usr/lib/udev/rules.d/70-blinkwright-probes.rules
echo "The package is right."
