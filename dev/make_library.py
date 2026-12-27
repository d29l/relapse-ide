#!/usr/bin/env python3
"""Writes made-up scripts for tests: make_library.py <folder>

iy.lua shows the same lines at the same places as the picture we compare with,
with filler between; 13,000 lines. wide.lua has one line of 149,000 characters.
"""
import pathlib, sys

HEAD = '''if IY_LOADED and not _G.IY_DEBUG == true then
    -- error("Infinite Yield is already running!",0)
    return
end
pcall(function() getgenv().IY_LOADED = true end)

COREGUI = game:GetService("CoreGui")
if not game:IsLoaded() then
    local notLoaded = Instance.new("Message")
    notLoaded.Parent = COREGUI
    notLoaded.Text = 'Infinite Yield is waiting for the game to load'
    game.Loaded:Wait()
    notLoaded:Destroy()
end

currentVersion = '5.9.3'

Players = game:GetService("Players")

'''.splitlines()
PARTS = "Holder:Frame Title:TextLabel Dark:Frame Cmdbar:TextBox CMDsF:ScrollingFrame cmdListLayout:UIListLayout SettingsButton:ImageButton ColorsButton:ImageButton Settings:Frame Prefix:TextLabel PrefixBox:TextBox Keybinds:TextLabel StayOpen:TextLabel Button:Frame On:TextButton Positions:TextLabel EventBind:TextLabel Plugins:TextLabel Example:TextButton".split()
HEAD += ['{} = Instance.new("{}")'.format(*part.split(":")) for part in PARTS]
CHMS = '''function CHMS(plr)
    task.spawn(function()
        for i,v in pairs(COREGUI:GetChildren()) do
            if v.Name == plr.Name..'_CHMS' then
                v:Destroy()
            end
        end
        wait()
        if plr.Character and plr.Name ~= Players.LocalPlayer.Name and not COREGUI:FindFirstChild(plr.Name..'_CHMS') then
            local ESPholder = Instance.new("Folder")
            ESPholder.Name = plr.Name..'_CHMS'
            ESPholder.Parent = COREGUI
            repeat wait(1) until plr.Character and getRoot(plr.Character) and plr.Character:FindFirstChildOfClass("Humanoid")
            for b,n in pairs (plr.Character:GetChildren()) do
                if (n:IsA("BasePart")) then
                    local a = Instance.new("BoxHandleAdornment")
                    a.Name = plr.Name
                    a.Parent = ESPholder
                    a.Adornee = n
                    a.AlwaysOnTop = true
                    a.ZIndex = 10
                    a.Size = n.Size
                    a.Transparency = espTransparency
                    a.Color = plr.TeamColor
                end
            end
            local addedFunc
            local teamChange
            local CHMSremoved
        end
    end)
end
'''.splitlines()
SMALL = '''Holder.Name = randomString()
Holder.Parent = PARENT
Holder.Active = true
Holder.BackgroundTransparency = 1
Holder.Position = UDim2.new(1, -250, 1, -220)
Holder.Size = UDim2.new(0, 250, 0, 220)
Holder.ZIndex = 10
table.insert(shade2, Holder)
'''.splitlines()


def filler(lines, until):
    block = 0
    while len(lines) < until:
        body = CHMS if block % 3 == 2 else SMALL
        lines += [line.replace("CHMS", f"CHMS{block}") for line in [""] + body]
        block += 1
    del lines[until:]


lines = list(HEAD)
filler(lines, 5420)
while any(line.startswith(" ") for line in lines[-1:]):
    lines.pop()
lines += [""] * (5427 - len(lines))
esp = ["function ESP(plr)", "    task.spawn(function()"]
esp += ["        for i,v in pairs(COREGUI:GetChildren()) do", "            if v.Name == plr.Name..'_ESP' then",
        "                v:Destroy()", "            end", "        end", "        wait()"]
esp += ["        if plr.Character and plr.Name ~= Players.LocalPlayer.Name and not COREGUI:FindFirstChild(plr.Name..'_ESP') then"]
esp += ['            local ESPholder = Instance.new("Folder")'] * 17
esp += ["            if plr.Character and plr.Character:FindFirstChild('Head') then"]
esp += ['                local TextLabel = Instance.new("TextLabel")'] * (5514 - 5455)
esp += ["                espLoopFunc = RunService.RenderStepped:Connect(espLoop)", "            end", "        end", "    end)", "end", ""]
lines += esp
assert len(lines) == 5519, len(lines)
lines += CHMS
filler(lines, 12990)
lines += [""] * 9 + ['print("ready", "done")']

folder = pathlib.Path(sys.argv[1])
for name in ("dex-full", "wayfinder"):
    (folder / name).mkdir(parents=True, exist_ok=True)
    (folder / name / "main.lua").write_text('print("main")\n')
(folder / "iy.lua").write_text("\n".join(lines) + "\n")
(folder / "etherion.lua").write_text('print("hello from etherion")\nwarn("careful")\n')
(folder / "folk.lua").write_text('local text = "folk"\nprint(text)\n')
(folder / "falcon-showcase-demo.txt").write_text("demo\n")
(folder / "wide.lua").write_text("local before = 1\nlocal wide = { " + "0x1234ABCD, " * 12416 + "}\nprint(before)\n")
