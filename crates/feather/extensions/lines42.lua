-- Lignes par fonction : la norme 42 en veut 25 au plus. Dans un fichier
-- qui a un header 42, les fonctions plus longues sont signalées à leur nom,
-- à l'ouverture et à chaque enregistrement ; la commande donne le compte de
-- chacune, dans n'importe quel fichier C.
feather.extension {
  description = "Signale les fonctions de plus de 25 lignes dans les fichiers qui ont un header 42 ; la commande compte chacune.",
  guide = [[
La norme 42 veut des fonctions de 25 lignes au plus. Dans un fichier qui a un header 42, chaque fonction plus longue est soulignée en jaune à son nom, à l'ouverture et à chaque enregistrement, avec son nombre de lignes.

Pour le compte de chaque fonction du fichier, dans la barre d'état :
- palette → « Lignes par fonction »

Les fonctions sont repérées au style 42 : l'accolade ouvrante seule en début de ligne, la fermante en début de ligne. Les lignes comptées sont celles entre les deux, comme norminette.
]],
}

local MAX = 25

-- 42 style: a function's body opens with "{" alone at the start of a line
-- and closes with "}" at the start of a line.
local function functions(text)
  local lines = {}
  for line in (text .. "\n"):gmatch("(.-)\n") do lines[#lines + 1] = line end
  local found, open = {}, nil
  for i, line in ipairs(lines) do
    if line:match("^{%s*$") then
      open = i
    elseif line:match("^}") and open then
      local signature = lines[open - 1] or ""
      local name = signature:match("([%w_]+)%s*%(") or "?"
      found[#found + 1] = { name = name, line = open - 1, count = i - open - 1 }
      open = nil
    end
  end
  return found
end

local function check(ctx)
  if ctx.language ~= "c" or not ctx.text:find("#+#    #+#", 1, true) then return end
  local problems = {}
  for _, f in ipairs(functions(ctx.text)) do
    if f.count > MAX then
      problems[#problems + 1] = {
        line = math.max(f.line, 1),
        message = f.name .. " : " .. f.count .. " lignes (" .. MAX .. " au plus)",
        severity = "warning",
      }
    end
  end
  ctx:diagnostics("lignes", problems)
end

feather.on("open", check)
feather.on("save", check)
feather.command { id = "lines42.count", title = "Lignes par fonction", run = function(ctx)
  local parts = {}
  for _, f in ipairs(functions(ctx.text)) do
    parts[#parts + 1] = f.name .. " " .. f.count .. (f.count > MAX and " ⚠" or "")
  end
  ctx:notify(#parts == 0 and "Aucune fonction" or table.concat(parts, " · "))
end }
