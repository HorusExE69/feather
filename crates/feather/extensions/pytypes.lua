-- Les types Python ajoutés tout seuls, comme un formateur, par autotyping
-- (installé par Feather : feather --install autotyping, ou Réglages →
-- Serveurs de langage). « sûrs » : seulement ce qui ne peut pas être faux
-- (-> None, les types de retour simples, les paramètres à valeur par
-- défaut) ; « plus » devine aussi d'après les noms.
feather.extension {
  description = "Ajoute les annotations de type évidentes à un fichier Python (autotyping), à la demande ou à chaque enregistrement.",
  guide = [[
Dans un fichier Python, palette (ctrl-shift-p), tape « typer » → « Python : typer le fichier ». Les annotations qui ne peuvent pas être fausses sont ajoutées d'un coup, et ctrl-z les retire :
- -> None pour une fonction qui ne renvoie rien
- les retours simples (int, str, bool…)
- les paramètres dont la valeur par défaut donne le type : verbose=False devient verbose: bool = False
- les méthodes comme __str__ ou __len__

« Python : typer plus » devine aussi d'après les noms (path, count…), et annote les variables dont la valeur ne laisse pas de doute : coucou = "coucou" devient coucou: str = "coucou", tabbb = [1, 4, 2] devient tabbb: list[int] = [1, 4, 2]. À relire.

« Python : typer à chaque enregistrement » le fait tout seul, comme un formateur, jusqu'à la fermeture de Feather. Si tu tapes pendant qu'il travaille, son résultat est abandonné : ta frappe passe d'abord.

Il faut autotyping : feather --install autotyping dans un terminal (3 Mo), ou Réglages → Serveurs de langage.
]],
}

local on_save = false

-- What cannot be wrong: None returns, simple returns, parameters whose
-- default tells their type, the usual magic methods.
local SAFE = { "--none-return", "--scalar-return", "--bool-param", "--int-param", "--float-param",
  "--str-param", "--bytes-param", "--annotate-magics" }

-- Variables: autotyping types functions only. The aggressive mode also
-- annotates a variable's first assignment in a function when the value is
-- a literal whose type is certain: "a" str, 42 int, 3.5 float, True bool,
-- b"a" bytes, [1, 2] list[int], {"a": 1} dict[str, int]. Anything else
-- (an empty list, mixed types, a call) is left alone.
local function literal_type(value)
  value = value:gsub("%s+$", "")
  if value:match("^[rRuUfF]?[rRbB]?\"") or value:match("^[rRuUfF]?[rRbB]?'") then
    if value:match("^[bB]") or value:match("^[rR][bB]") then return "bytes" end
    return "str"
  end
  if value == "True" or value == "False" then return "bool" end
  if value:match("^%-?%d+$") then return "int" end
  if value:match("^%-?%d+%.%d*$") or value:match("^%-?%d*%.%d+$") then return "float" end
  return nil
end

-- The items of [a, b, c] (top-level commas only), or nil.
local function items(body)
  local list, depth, current, quote = {}, 0, "", nil
  for c in body:gmatch(".") do
    if quote then
      current = current .. c
      if c == quote then quote = nil end
    elseif c == "\"" or c == "'" then
      quote = c
      current = current .. c
    elseif c == "[" or c == "(" or c == "{" then
      depth = depth + 1
      current = current .. c
    elseif c == "]" or c == ")" or c == "}" then
      depth = depth - 1
      current = current .. c
    elseif c == "," and depth == 0 then
      list[#list + 1] = current
      current = ""
    else
      current = current .. c
    end
  end
  if current:match("%S") then list[#list + 1] = current end
  return list
end

-- One type for all the values, int widened to float, or nil.
local function common(types)
  local result
  for _, t in ipairs(types) do
    if not t then return nil end
    if result == nil or result == t then
      result = t
    elseif (result == "int" and t == "float") or (result == "float" and t == "int") then
      result = "float"
    else
      return nil
    end
  end
  return result
end

local function value_type(value)
  value = value:gsub("%s+$", "")
  local simple = literal_type(value)
  if simple then return simple end
  local list = value:match("^%[(.*)%]$")
  if list then
    local types = {}
    for _, item in ipairs(items(list)) do types[#types + 1] = literal_type(item:match("^%s*(.-)%s*$")) end
    local t = #types > 0 and common(types)
    return t and ("list[" .. t .. "]") or nil
  end
  local dict = value:match("^{(.*)}$")
  if dict then
    local keys, values = {}, {}
    for _, item in ipairs(items(dict)) do
      local k, v = item:match("^%s*(.-)%s*:%s*(.-)%s*$")
      if not k then return nil end
      keys[#keys + 1] = literal_type(k)
      values[#values + 1] = literal_type(v)
    end
    local k, v = #keys > 0 and common(keys), #values > 0 and common(values)
    return (k and v) and ("dict[" .. k .. ", " .. v .. "]") or nil
  end
  return nil
end

local function annotate_variables(text)
  local out, seen = {}, {}
  for line in (text .. "\n"):gmatch("(.-)\n") do
    if line:match("^%s*def ") or line:match("^%s*class ") then seen = {} end
    local indent, name, value = line:match("^(%s*)([%a_][%w_]*)%s*=%s*(.+)$")
    if name and not value:match("^=") and not seen[name] and not line:find("#", 1, true) then
      seen[name] = true
      local t = value_type(value)
      if t then line = indent .. name .. ": " .. t .. " = " .. value end
    elseif name then
      seen[name] = true
    end
    out[#out + 1] = line
  end
  -- The split above ends with an empty piece when the text ends with a
  -- newline: joined back, the text keeps its ending.
  return table.concat(out, "\n")
end

local function add_types(ctx, flags, quiet)
  if ctx.language ~= "python" then
    if not quiet then ctx:notify("Types : pour un fichier Python") end
    return
  end
  local aggressive = flags[1] == "--aggressive"
  local tool = feather.find("autotyping")
  if not tool then
    if aggressive then
      -- The variables at least; the functions need autotyping.
      local typed = annotate_variables(ctx.text)
      if typed ~= ctx.text then ctx:set_text(typed) end
    end
    if not quiet then ctx:notify("autotyping n'est pas installé (pour les fonctions) : feather --install autotyping") end
    return
  end
  -- On a copy of the editor's text (saved or not).
  local copy = os.tmpname() .. ".py"
  local file = io.open(copy, "w")
  if not file then return end
  file:write(ctx.text)
  file:close()
  local before = ctx.text
  local command = { tool }
  for _, flag in ipairs(flags) do command[#command + 1] = flag end
  command[#command + 1] = copy
  command.done = function(ctx, r)
    local file = io.open(copy, "r")
    local typed = file and file:read("a")
    if file then file:close() end
    os.remove(copy)
    if r.code ~= 0 or not typed then
      if not quiet then ctx:notify("autotyping : " .. ((r.stderr:match("[^\n]+%s*$")) or "échec")) end
      return
    end
    if aggressive then typed = annotate_variables(typed) end
    -- Typed meanwhile: that wins.
    if ctx.text ~= before then return end
    if typed == before then
      if not quiet then ctx:notify("Types : rien à ajouter") end
      return
    end
    ctx:set_text(typed)
    if not quiet then ctx:notify("Types ajoutés (ctrl-z pour annuler)") end
  end
  ctx:run(command)
end

feather.command { id = "pytypes.safe", title = "Python : typer le fichier (ajouter les types)", run = function(ctx) add_types(ctx, SAFE, false) end }
feather.command { id = "pytypes.aggressive", title = "Python : typer plus (deviner d'après les noms)", run = function(ctx) add_types(ctx, { "--aggressive" }, false) end }
feather.command { id = "pytypes.on_save", title = "Python : typer à chaque enregistrement (activer ou couper)", run = function(ctx)
  on_save = not on_save
  ctx:notify(on_save and "Types à chaque enregistrement : activés (jusqu'à la fermeture de Feather)" or "Types à chaque enregistrement : coupés")
end }
feather.on("save", function(ctx) if on_save then add_types(ctx, SAFE, true) end end)
