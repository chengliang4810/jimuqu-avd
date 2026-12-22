#!/bin/bash
set -euo pipefail

template=packaging/fpk-native
name=$(awk '$1=="appname" {print $3}' "$template/manifest")
version=$(awk '$1=="version" {print $3}' "$template/manifest")
[[ $(uname -m) == x86_64 && $name == jimuqu-avd-native && -n $version ]]
out="$PWD/dist/fpk"
mkdir -p "$out"
stage=$(mktemp -d)
trap 'rm -rf -- "$stage"' EXIT
mkdir -p "$stage"/{cmd,config,wizard,app/{bin,ui/images,web}}
install -m 644 "$template"/{manifest,ICON.PNG,ICON_256.PNG} "$stage/"
install -m 755 "$template"/cmd/* "$stage/cmd/"
install -m 644 "$template"/config/{privilege,resource} "$stage/config/"
install -m 644 "$template"/wizard/{install,config} "$stage/wizard/"
install -m 644 "$template/app/ui/config" "$stage/app/ui/"
install -m 644 "$template/ICON.PNG" "$stage/app/ui/images/icon_64.png"
install -m 644 "$template/ICON_256.PNG" "$stage/app/ui/images/icon_256.png"
sed -i 's/\r$//' "$stage"/{manifest,cmd/*,config/*,wizard/*,app/ui/config}
for script in "$stage"/cmd/*; do bash -n "$script"; done
install -m 755 target/release/avd core/target/release/concord "$stage/app/bin/"
strip --strip-unneeded "$stage/app/bin/avd"
install -m 644 core/LICENSE "$stage/app/concord.LICENSE"
cp -R web/dist "$stage/app/web/"
test -s "$stage/app/web/dist/index.html"
"$stage/app/bin/concord" --version

cd "$out"
file="AVD.fpk"
(cd "$stage" && fnpack build --nosign)
install -m 644 "$stage/$name.fpk" "$file"
sha256sum "$file" > "$file.sha256"
sha256sum -c "$file.sha256"
