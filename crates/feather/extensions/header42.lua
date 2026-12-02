-- Le header 42, comme le stdheader de vim : ctrl-alt-h l'ajoute (ou le
-- met à jour), et la ligne « Updated » se met à jour quand un fichier qui
-- en a un est modifié puis enregistré. Le login vient de $USER, le mail de
-- $MAIL (sinon login@student.42.fr).
feather.extension {
  description = "Le header 42 : ctrl-alt-h l'ajoute, « Updated » suit les enregistrements ($USER, $MAIL).",
  guide = [[
ctrl-alt-h ajoute le header 42 en haut du fichier, au caractère près comme le stdheader de vim (80 colonnes, l'art 42). S'il y en a déjà un, il est remis à jour en gardant sa date de création.

Ensuite, à chaque enregistrement d'un fichier modifié, la ligne « Updated » prend la date et l'heure. Un enregistrement sans modification ne la change pas.

- C, C++ : en /* … */
- Python, shell, Makefile : en # … #

Le login vient de la variable USER et le mail de MAIL (sinon login@student.42.fr). Pour ton vrai mail, ajoute export MAIL="login@student.42lyon.fr" dans ton ~/.zshrc. La touche se change dans keymap.toml ou Réglages → Raccourcis.
]],
}

local WIDTH, MARGIN = 80, 5
local ART = {
  "        :::      ::::::::",
  "      :+:      :+:    :+:",
  "    +:+ +:+         +:+  ",
  "  +#+  +:+       +#+     ",
  "+#+#+#+#+#+   +#+        ",
  "     #+#    #+#          ",
  "    ###   ########.fr    ",
}

-- Les délimiteurs de commentaire du langage, ou rien (pas de header).
local function style(ctx)
  local name = ctx.path and ctx.path:match("[^/]+$") or ""
  if ctx.language == "c" or ctx.language == "cpp" then return "/*", "*/" end
  if ctx.language == "python" or ctx.language == "bash" or ctx.language == "make"
      or name == "Makefile" then return "#", "#" end
  return nil
end

local function user() return os.getenv("USER") or "marvin" end
local function mail() return os.getenv("MAIL") ~= "" and os.getenv("MAIL") or (user() .. "@student.42.fr") end

local function text_line(s, e, left, right)
  left = left:sub(1, WIDTH - MARGIN * 2 - #right)
  return s .. string.rep(" ", MARGIN - #s) .. left
      .. string.rep(" ", WIDTH - MARGIN * 2 - #left - #right) .. right
      .. string.rep(" ", MARGIN - #e) .. e
end

local function header(ctx, created)
  local s, e = style(ctx)
  local date = os.date("%Y/%m/%d %H:%M:%S")
  local name = ctx.path:match("[^/]+$")
  local border = s .. " " .. string.rep("*", WIDTH - #s - #e - 2) .. " " .. e
  return table.concat({
    border,
    text_line(s, e, "", ""),
    text_line(s, e, "", ART[1]),
    text_line(s, e, name, ART[2]),
    text_line(s, e, "", ART[3]),
    text_line(s, e, "By: " .. user() .. " <" .. mail() .. ">", ART[4]),
    text_line(s, e, "", ART[5]),
    text_line(s, e, "Created: " .. (created or (date .. " by " .. user())), ART[6]),
    text_line(s, e, "Updated: " .. date .. " by " .. user(), ART[7]),
    text_line(s, e, "", ""),
    border,
  }, "\n") .. "\n"
end

local function lines_of(text)
  local lines = {}
  for line in (text .. "\n"):gmatch("(.-)\n") do lines[#lines + 1] = line end
  return lines
end

-- The file's header, if it has one: its "Created" part and the rest of
-- the text after it.
local function existing(ctx)
  local lines = lines_of(ctx.text)
  if #lines < 11 or not (lines[9] or ""):find("Updated: ") then return nil end
  local created = (lines[8] or ""):match("Created: (.- by %S+)")
  local rest = table.concat(lines, "\n", 12)
  return created, rest
end

-- The text without the "Updated" line, to tell a real change from the
-- update itself (which would otherwise trigger another save, forever).
local function body(text)
  return (text:gsub("[^\n]*Updated: [^\n]*", "", 1))
end
local seen = {}

feather.command { id = "header42.insert", title = "Header 42 : ajouter ou mettre à jour", key = "ctrl-alt-h", run = function(ctx)
  if not ctx.path or not style(ctx) then
    ctx:notify("Header 42 : pas pour ce type de fichier")
    return
  end
  local created, rest = existing(ctx)
  if created then
    ctx:set_text(header(ctx, created) .. rest)
  else
    ctx:set_text(header(ctx) .. (ctx.text:sub(1, 1) == "\n" and "" or "\n") .. ctx.text)
  end
end }

feather.on("open", function(ctx) if ctx.path then seen[ctx.path] = body(ctx.text) end end)

feather.on("save", function(ctx)
  if not ctx.path or not style(ctx) then return end
  local created, rest = existing(ctx)
  if not created then return end
  local now = body(ctx.text)
  if seen[ctx.path] == now then return end
  seen[ctx.path] = now
  ctx:set_text(header(ctx, created) .. rest)
end)
