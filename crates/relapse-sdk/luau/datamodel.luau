-- From Lapse (GPL-3.0-or-later), luau/datamodel.luau. Same key and channel, so the UIs can share it.
-- Answers the editor's suggestions with what is really in the game. Read-only: it never changes,
-- creates or fires anything.
--
--   IDE -> game  {op="resolve", id, path={{n="game"},{n="Workspace"},{n="Players",k="service"},...}, prefix}
--   game -> IDE  {type="resolved", id, ok, class, children={{n,c},...}, more} | {type="resolved", id, ok=false, error}
--
-- A path step is a property or child (`.Name`), a service (k="service":
-- GetService/FindService) or a child by name (k="child": FindFirstChild/WaitForChild).

local VERSION = 2
local KEY = "__lapse_datamodel"
local CHANNEL = "lapse.datamodel.v1"
local env = getgenv()
local existing = env[KEY]
if existing and (existing.version or 0) >= VERSION and existing.publish then
	existing.publish()
	return
elseif existing and existing.shutdown then
	existing.shutdown()
end

local safeCall = clonefunction(pcall)
local stringify = clonefunction(tostring)
local kind = clonefunction(typeof)
local MAX_CHILDREN = 2000

local helper = { version = VERSION }

local function step(instance, segment)
	local name = segment.n
	if type(name) ~= "string" then
		return nil
	end
	if segment.k == "service" then
		local ok, service = safeCall(instance.FindService, instance, name)
		if ok and service then
			return service
		end
		ok, service = safeCall(instance.GetService, instance, name)
		return ok and service or nil
	elseif segment.k == "child" then
		local ok, child = safeCall(instance.FindFirstChild, instance, name)
		return ok and child or nil
	end
	-- Plain indexing: a property that holds an Instance, else a child.
	local ok, value = safeCall(function()
		return instance[name]
	end)
	if ok and kind(value) == "Instance" then
		return value
	end
	if ok and value ~= nil then
		return nil
	end
	local found, child = safeCall(instance.FindFirstChild, instance, name)
	return found and child or nil
end

local function resolve(message)
	local path = message.path
	if type(path) ~= "table" or type(path[1]) ~= "table" then
		return { ok = false, error = "bad path" }
	end
	local root = path[1].n
	local instance = (root == "game" and game) or ((root == "workspace" or root == "Workspace") and workspace) or nil
	if not instance then
		return { ok = false, error = "unknown root" }
	end
	for i = 2, #path do
		instance = step(instance, path[i])
		if not instance then
			return { ok = false, error = "not found" }
		end
	end
	local prefix = type(message.prefix) == "string" and string.lower(message.prefix) or ""
	local children, seen, total = {}, {}, 0
	local ok, list = safeCall(instance.GetChildren, instance)
	if ok then
		for _, child in list do
			local name = child.Name
			if not seen[name] and (prefix == "" or string.sub(string.lower(name), 1, #prefix) == prefix) then
				seen[name] = true
				total += 1
				if #children < MAX_CHILDREN then
					children[#children + 1] = { n = name, c = child.ClassName }
				end
			end
		end
	end
	return { ok = true, class = instance.ClassName, children = children, more = total - #children }
end

function helper.publish()
	if helper.channel and helper.channel.IsPublished then
		return
	end
	local channel = RelapseChannel.new(CHANNEL)
	helper.channel = channel
	channel.Connected:Connect(function(connection)
		connection.MessageReceived:Connect(function(message)
			if type(message) ~= "table" or message.op ~= "resolve" then
				return
			end
			local ok, result = safeCall(resolve, message)
			if not ok then
				result = { ok = false, error = stringify(result) }
			end
			result.type = "resolved"
			result.id = message.id
			if not safeCall(connection.Send, connection, result) then
				safeCall(connection.Send, connection, { type = "resolved", id = message.id, ok = false, error = "send failed" })
			end
		end)
	end)
end

function helper.shutdown()
	if helper.channel then
		safeCall(helper.channel.Close, helper.channel)
	end
end

env[KEY] = helper
helper.publish()
