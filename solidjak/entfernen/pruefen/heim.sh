H=$1; rm -rf "$H"; mkdir -p "$H"/{Applications/"Solid JAK.app"/Contents/MacOS,SolidJAK/Update25/solidcraft/{crates,apps,target/release/deps},SolidJAK-Sicherungen/2026,Downloads,Desktop,"Library/Application Support/SolidCraft/recovery","Library/Application Support/Claude",Library/Caches/SolidCraft,Documents,.codex}
echo '<string>de.jak.solidjak</string>' > "$H/Applications/Solid JAK.app/Contents/Info.plist"
m(){ dd if=/dev/zero of="$2" bs=1048576 count=$1 2>/dev/null; }
m 30 "$H/Applications/Solid JAK.app/Contents/MacOS/SolidJAK"; touch "$H/SolidJAK/Update25/solidcraft/Cargo.toml"
for i in $(seq 1 60); do m 1 "$H/SolidJAK/Update25/solidcraft/target/release/deps/x$i"; done; for i in $(seq 1 2000); do echo $i > "$H/SolidJAK/Update25/solidcraft/target/release/y$i"; done
m 20 "$H/SolidJAK-Sicherungen/2026/alt"; m 9 "$H/Downloads/SolidJAK_Update_26.zip"; m 6 "$H/Downloads/Solid JAK 27.zip"; echo Teil > "$H/Downloads/Platte.step"; echo Urlaub > "$H/Downloads/Urlaub.zip"; echo r > "$H/Library/Application Support/SolidCraft/recovery/7.sc"; m 3 "$H/Library/Application Support/SolidCraft/t.json"; m 1 "$H/Library/Caches/SolidCraft/x"
echo G0 > "$H/SolidJAK/Halter.tap"; echo K > "$H/Documents/Halter.sc"; ln -s "$H/Documents" "$H/SolidJAK/Verweis"
echo '{"theme":"dark","mcpServers":{"anderes":{"command":"x"},"solidcraft":{"command":"/a/solidcraft-cli","args":["mcp"]}}}' > "$H/Library/Application Support/Claude/claude_desktop_config.json"; printf '[mcp_servers.solidcraft]\ncommand = "/a/solidcraft-cli"\nargs = ["mcp"]\n' > "$H/.codex/config.toml"
