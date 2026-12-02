-- norminette : à l'ouverture et à chaque enregistrement d'un .c ou d'un .h
-- qui a un header 42 (un fichier de projet 42 ; les autres C ne sont pas
-- concernés), la norme vérifiée, ses erreurs soulignées dans le code. La
-- commande vérifie n'importe quel fichier. Rien ne se passe si norminette
-- n'est pas installée.
feather.extension {
  description = "Souligne les erreurs de norme dans les .c et .h qui ont un header 42 (norminette), à l'ouverture et à chaque enregistrement.",
  guide = [[
Ouvre ou enregistre un .c ou un .h qui a un header 42 : norminette le vérifie en arrière-plan et chaque erreur est soulignée en rouge, à sa ligne et à sa colonne. Passe la souris dessus pour le message (avec la règle, comme BRACE_NEWLINE) ; F8 va à la suivante, les flèches en haut et en bas montrent celles qui sont hors de l'écran.

Seuls les fichiers qui ont un header 42 sont vérifiés tout seuls, pour ne pas couvrir d'erreurs un projet C qui n'est pas de 42. Pour vérifier n'importe quel fichier, et voir le total dans la barre d'état :
- palette (ctrl-shift-p) → « Norminette : vérifier le fichier »

Il faut norminette dans le PATH (elle y est sur les postes 42). Sans elle, l'extension ne fait rien.
]],
}

local function has_42_header(ctx)
  return ctx.text:find("#+#    #+#", 1, true) ~= nil
end

local function is_c(ctx)
  return ctx.path ~= nil and (ctx.path:match("%.c$") or ctx.path:match("%.h$"))
end

-- norminette compte une tabulation jusqu'au multiple de 4 suivant : sa
-- colonne en caractères de la ligne.
local function char_column(line_text, visual)
  local col, chars = 1, 1
  for c in line_text:gmatch(".") do
    if col >= visual then break end
    if c == "\t" then col = col + 4 - ((col - 1) % 4) else col = col + 1 end
    chars = chars + 1
  end
  return chars
end

local function lines_of(text)
  local lines = {}
  for line in (text .. "\n"):gmatch("(.-)\n") do lines[#lines + 1] = line end
  return lines
end

local function check(ctx, quiet)
  if not is_c(ctx) then return end
  ctx:run { "norminette", ctx.path, done = function(ctx, r)
    if r.code == -1 then
      if not quiet then ctx:notify("norminette n'est pas installée") end
      return
    end
    local lines = lines_of(ctx.text)
    local problems = {}
    local output = r.stdout:gsub("\27%[[%d;]*m", "")
    for rule, line, col, message in output:gmatch("Error: (%S+)%s*%(line:%s*(%d+), col:%s*(%d+)%):%s*([^\n]*)") do
      line = tonumber(line)
      problems[#problems + 1] = {
        line = line,
        column = char_column(lines[line] or "", tonumber(col)),
        message = message .. " (" .. rule .. ")",
        severity = "error",
      }
    end
    ctx:diagnostics("norminette", problems)
    if not quiet then
      ctx:notify(#problems == 0 and "norminette : OK" or ("norminette : " .. #problems .. " erreur(s)"))
    end
  end }
end

feather.on("save", function(ctx) if has_42_header(ctx) then check(ctx, true) end end)
feather.on("open", function(ctx) if has_42_header(ctx) then check(ctx, true) end end)
feather.command { id = "norminette.check", title = "Norminette : vérifier le fichier", run = function(ctx) check(ctx, false) end }
