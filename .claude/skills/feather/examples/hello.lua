-- Une commande dans la palette et sur une touche, qui insère du texte au
-- curseur et affiche un message.
feather.extension {
  description = "Insère un commentaire avec le nom du fichier.",
  guide = [[
ctrl-alt-j (ou la palette : « Bonjour : signer ») insère un commentaire avec le nom du fichier au curseur.
]],
}

feather.command {
  id = "hello.sign",
  title = "Bonjour : signer",
  key = "ctrl-alt-j",
  run = function(ctx)
    local name = ctx.path and ctx.path:match("[^/]+$") or "sans titre"
    local open, close = "/* ", " */"
    if ctx.language == "python" or ctx.language == "bash" then open, close = "# ", "" end
    ctx:insert(open .. "écrit dans " .. name .. close)
    ctx:notify("signé ligne " .. ctx.line)
  end,
}
