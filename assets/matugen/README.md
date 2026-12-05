# matugen template

This application follows the desktop theme when matugen generates one for it.

1. Copy `nextlayer-colors.json` into your matugen templates:

   ```fish
   cp assets/matugen/nextlayer-colors.json ~/.config/matugen/templates/
   ```

2. Tell matugen to render it, in `~/.config/matugen/config.toml`:

   ```toml
   [templates.nextlayer]
   input_path = '~/.config/matugen/templates/nextlayer-colors.json'
   output_path = '~/.cache/matugen/nextlayer-colors.json'
   ```

3. Re-run matugen (`matugen image …`). Start NextLayer-Rust, pick **System (matugen)**
   in the header — the keys the application reads are the twelve in the template; the
   rest of matugen's palette is not used.

The file is read at start-up from `~/.cache/matugen/nextlayer-colors.json`, or from
`$NEXTLAYER_PALETTE` if you point it elsewhere. Without matugen, the five built-in
schemes (Catppuccin, Nord, Gruvbox, Dracula, Tokyo Night) are always available.
