-- Les types Python ajoutés tout seuls, comme un formateur, par autotyping
-- (installé par Feather : feather --install autotyping, ou Réglages →
-- Serveurs de langage). « sûrs » : seulement ce qui ne peut pas être faux
-- (-> None, les types de retour simples, les paramètres à valeur par
-- défaut) ; « plus » devine aussi d'après les noms.
feather.extension { description = "Ajoute les annotations de type évidentes à un fichier Python (autotyping), à la demande ou à chaque enregistrement." }

local on_save = false

-- What cannot be wrong: None returns, simple returns, parameters whose
-- default tells their type, the usual magic methods.
local SAFE = { "--none-return", "--scalar-return", "--bool-param", "--int-param", "--float-param",
  "--str-param", "--bytes-param", "--annotate-magics" }

local function add_types(ctx, flags, quiet)
  if ctx.language ~= "python" then
    if not quiet then ctx:notify("Types : pour un fichier Python") end
    return
  end
  local tool = feather.find("autotyping")
  if not tool then
    if not quiet then ctx:notify("autotyping n'est pas installé : feather --install autotyping (ou Réglages → Serveurs de langage)") end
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

feather.command { id = "pytypes.safe", title = "Python : ajouter les types", run = function(ctx) add_types(ctx, SAFE, false) end }
feather.command { id = "pytypes.aggressive", title = "Python : ajouter les types (plus agressif)", run = function(ctx) add_types(ctx, { "--aggressive" }, false) end }
feather.command { id = "pytypes.on_save", title = "Python : types à chaque enregistrement (activer ou couper)", run = function(ctx)
  on_save = not on_save
  ctx:notify(on_save and "Types à chaque enregistrement : activés (jusqu'à la fermeture de Feather)" or "Types à chaque enregistrement : coupés")
end }
feather.on("save", function(ctx) if on_save then add_types(ctx, SAFE, true) end end)
