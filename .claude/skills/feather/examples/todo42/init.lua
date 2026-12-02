-- Souligne les TODO à chaque enregistrement et à l'ouverture ; une
-- commande les compte. Le dossier apporte aussi un thème (themes/).
feather.extension {
  description = "Souligne les TODO et FIXME ; « TODO : compter » les compte.",
  guide = [[
À l'ouverture et à chaque enregistrement, chaque TODO ou FIXME du fichier est souligné (en jaune pour TODO, en rouge pour FIXME). F8 va de l'un à l'autre.

- palette → « TODO : compter » : le nombre de chacun dans la barre d'état

L'extension apporte aussi le thème « Todo nuit » (Réglages → Apparence).
]],
}

local function scan(text)
  local problems, todo, fixme = {}, 0, 0
  local n = 0
  for line in (text .. "\n"):gmatch("(.-)\n") do
    n = n + 1
    local s, e, word = line:find("(TODO)")
    if not s then s, e, word = line:find("(FIXME)") end
    if s then
      if word == "TODO" then todo = todo + 1 else fixme = fixme + 1 end
      problems[#problems + 1] = { line = n, column = s, end_column = e + 1,
        message = word .. " : " .. (line:sub(e + 1):gsub("^[%s:]+", "")),
        severity = word == "FIXME" and "error" or "warning" }
    end
  end
  return problems, todo, fixme
end

local function mark(ctx)
  local problems = scan(ctx.text)
  ctx:diagnostics("todo", problems)
end

feather.on("open", mark)
feather.on("save", mark)
feather.command { id = "todo42.count", title = "TODO : compter", run = function(ctx)
  local _, todo, fixme = scan(ctx.text)
  ctx:notify(todo .. " TODO, " .. fixme .. " FIXME")
end }
