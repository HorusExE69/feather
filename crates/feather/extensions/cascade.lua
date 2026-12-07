feather.extension {
  description = "Ce que tu tapes s'envole en petit au-dessus du curseur, en cascade.",
  guide = [[
Chaque caractère tapé apparaît en petit juste au-dessus du curseur, puis monte en s'effaçant : en tapant vite, les lettres forment une cascade.

Coupée au départ : allume-la avec le bouton de cette page.

Ses réglages, plus bas sur cette page (Entrée pour valider) :
- size : la taille du texte, en pixels ;
- color : sa couleur, en "#rrggbb" (ou "#rrggbbaa" avec la transparence), ou une couleur du thème : "primary", "foreground", "muted", "keyword", "string", "function", "type"… ;
- seconds : le temps avant qu'il disparaisse ;
- rise : la hauteur de sa montée, en pixels.

Ils vont dans settings.toml, sous [extensions.options.cascade].
]],
}

local opt = feather.options {
  size = 11,
  color = "primary",
  seconds = 1.2,
  rise = 48,
}

feather.on("type", function(ctx)
  -- Les espaces ne se voient pas : rien à faire monter.
  if ctx.typed:match("^%s*$") then
    return
  end
  ctx:float {
    text = ctx.typed,
    size = opt.size,
    color = opt.color,
    seconds = opt.seconds,
    rise = opt.rise,
  }
end)
