-- What Relapse adds to Luau, for completion and warnings. One line of help above each.
-- luau-lsp reads this after roblox.d.luau. Edit it by hand when Relapse gets something new.

declare extern type Drawing with
	Visible: boolean
	ZIndex: number
	Transparency: number
	Color: Color3
	-- Line
	From: Vector2
	To: Vector2
	Thickness: number
	-- Text
	Text: string
	TextBounds: Vector2
	Size: any
	Center: boolean
	Outline: boolean
	OutlineColor: Color3
	Font: number
	Position: Vector2
	-- Circle and shapes
	Radius: number
	NumSides: number
	Filled: boolean
	Data: string
	PointA: Vector2
	PointB: Vector2
	PointC: Vector2
	PointD: Vector2
	function Destroy(self): ()
	function Remove(self): ()
end

declare extern type Connection with
	Enabled: boolean
	Function: ((...any) -> ...any)?
	Thread: thread?
	ForeignState: boolean
	LuaConnection: boolean
	function Fire(self, ...: any): ()
	function Defer(self, ...: any): ()
	function Disconnect(self): ()
	function Disable(self): ()
	function Enable(self): ()
end

declare extern type WebSocket with
	OnMessage: RBXScriptSignal<string>
	OnClose: RBXScriptSignal
	function Send(self, data: string): ()
	function Close(self): ()
end

declare extern type ChannelConnection with
	Id: number
	Connected: boolean
	MessageReceived: RBXScriptSignal<any>
	function Send(self, value: any): ()
	function Close(self): ()
end

declare extern type Channel with
	Name: string
	Connected: RBXScriptSignal<ChannelConnection>
	IsPublished: boolean
	function Close(self): ()
	function DisconnectAll(self): ()
end

declare extern type RakNetPacket with
	data: string
	direction: string
	function Block(self): RakNetPacket
	function SetData(self, data: string | buffer | { number }): RakNetPacket
end

declare extern type Signal with
	function Connect(self, callback: (...any) -> ...any): Connection
	function Once(self, callback: (...any) -> ...any): Connection
	function Fire(self, ...: any): ()
	function Wait(self): ...any
	function Destroy(self): ()
end

type RequestOptions = {
	Url: string,
	Method: string?,
	Headers: { [string]: string }?,
	Cookies: { [string]: string }?,
	Body: string?,
}
type RequestResponse = {
	Success: boolean,
	StatusCode: number,
	StatusMessage: string,
	Headers: { [string]: string },
	Body: string,
}

-- Returns whether the current thread was created by the executor.
declare function checkcaller(): boolean
-- Clones a Luau function, optionally with a new environment.
declare function clonefunction<F>(func: F): F
-- Returns a hash of a function's bytecode.
declare function getfunctionhash(func: ((...any) -> ...any)): string
-- Replaces a function with a hook and returns the original. Aliases: hookfunc, replaceclosure.
declare function hookfunction<F>(original: F, hook: F): F
-- Replaces a function with a hook and returns the original. Aliases: hookfunc, replaceclosure.
declare function hookfunc<F>(original: F, hook: F): F
-- Replaces a function with a hook and returns the original. Aliases: hookfunc, replaceclosure.
declare function replaceclosure<F>(original: F, hook: F): F
-- Hooks a metamethod on an object and returns the original.
declare function hookmetamethod(object: any, method: string, hook: ((...any) -> ...any)): ((...any) -> ...any)
-- Returns whether the value is a C closure.
declare function iscclosure(value: any): boolean
-- Returns whether the closure was created by the executor. Aliases: checkclosure, isourclosure.
declare function isexecutorclosure(func: ((...any) -> ...any)): boolean
-- Returns whether the closure was created by the executor. Aliases: checkclosure, isourclosure.
declare function checkclosure(func: ((...any) -> ...any)): boolean
-- Returns whether the closure was created by the executor. Aliases: checkclosure, isourclosure.
declare function isourclosure(func: ((...any) -> ...any)): boolean
-- Returns whether a function currently has an active hook.
declare function isfunctionhooked(func: ((...any) -> ...any)): boolean
-- Returns whether the value is a Luau closure.
declare function islclosure(value: any): boolean
-- Wraps a Luau function as a C closure.
declare function newcclosure<F>(func: F): F
-- Restores a hooked function to its original. Alias: restorefunc.
declare function restorefunction(func: ((...any) -> ...any)): ()
-- Restores a hooked function to its original. Alias: restorefunc.
declare function restorefunc(func: ((...any) -> ...any)): ()
-- Clears the internal cache of drawing objects.
declare function cleardrawcache(): ()
-- Returns a property from a drawing object.
declare function getrenderproperty(object: any, property: string): any
-- Returns whether the value is a drawing object.
declare function isrenderobj(value: any): boolean
-- Sets a property on a drawing object.
declare function setrenderproperty(object: any, property: string, value: any): ()
-- Decodes a Base64 string back to its original data. Aliases: base64_decode, base64.decode.
declare function base64decode(data: string): string
-- Decodes a Base64 string back to its original data. Aliases: base64_decode, base64.decode.
declare function base64_decode(data: string): string
-- Encodes data into a Base64 string. Aliases: base64_encode, base64.encode.
declare function base64encode(data: string): string
-- Encodes data into a Base64 string. Aliases: base64_encode, base64.encode.
declare function base64_encode(data: string): string
-- Compresses data using the LZ4 algorithm.
declare function lz4compress(data: string): string
-- Decompresses LZ4-compressed data.
declare function lz4decompress(data: string): string
-- Returns a table of garbage-collected objects. Functions and userdata are always included. Pass true to include tables.
declare function getgc(includeTables: boolean?): { any }
-- Returns heap statistics for the Lua garbage collector.
declare function getgcheapstats(): { [string]: any }
-- Returns the executor's shared global environment table.
declare function getgenv(): { [any]: any }
-- Returns the Luau registry table.
declare function getreg(): { [any]: any }
-- Returns the Roblox global environment table.
declare function getrenv(): { [any]: any }
-- Searches the garbage collector with a filter table. Pass true as the third argument to return only the first match.
declare function filtergc(kind: string, filter: { [any]: any }, returnOne: boolean?): any
-- Appends data to the end of a file.
declare function appendfile(path: string, data: string): ()
-- Deletes a file from the workspace.
declare function delfile(path: string): ()
-- Deletes a folder from the workspace.
declare function delfolder(path: string): ()
-- Returns a content URL for a workspace file. Alias: getsynasset.
declare function getcustomasset(path: string): string
-- Returns a content URL for a workspace file. Alias: getsynasset.
declare function getsynasset(path: string): string
-- Returns whether the path is a file.
declare function isfile(path: string): boolean
-- Returns whether the path is a folder.
declare function isfolder(path: string): boolean
-- Lists files and folders inside a directory.
declare function listfiles(path: string?): { string }
-- Loads a Luau chunk from a file.
declare function loadfile(path: string): (((...any) -> ...any)?, string?)
-- Creates a new folder in the workspace.
declare function makefolder(path: string): ()
-- Reads the contents of a file.
declare function readfile(path: string): string
-- Writes data to a file, overwriting it.
declare function writefile(path: string, data: string): ()
-- Loads a local asset by id through InsertService. Alias: getobjects.
declare function getobjects(assetId: string): { Instance }
-- Returns a new reference to an Instance. Alias: clonereference.
declare function cloneref<T>(instance: T): T
-- Returns a new reference to an Instance. Alias: clonereference.
declare function clonereference<T>(instance: T): T
-- Compares two Instances for equality by pointer.
declare function compareinstances(a: Instance, b: Instance): boolean
-- Fires a ClickDetector's click event.
declare function fireclickdetector(detector: ClickDetector, distance: number?, event: string?): ()
-- Triggers a ProximityPrompt.
declare function fireproximityprompt(prompt: ProximityPrompt): ()
-- Fires a touch interest between two parts.
declare function firetouchinterest(part: BasePart, target: BasePart, toggle: boolean | number): ()
-- Returns the callback bound to a property. Alias: getcallbackmember.
declare function getcallbackvalue(object: any, property: string): ((...any) -> ...any)
-- Returns the callback bound to a property. Alias: getcallbackmember.
declare function getcallbackmember(object: any, property: string): ((...any) -> ...any)
-- Returns the executor's hidden UI container. Alias: get_hidden_gui.
declare function gethui(): Instance
-- Returns the executor's hidden UI container. Alias: get_hidden_gui.
declare function get_hidden_gui(): Instance
-- Returns every Instance currently in memory.
declare function getinstances(): { Instance }
-- Returns every parentless Instance in memory.
declare function getnilinstances(): { Instance }
-- Returns whether the local client owns the part's network physics. Alias: is_network_owner.
declare function isnetworkowner(part: BasePart): boolean
-- Returns whether the local client owns the part's network physics. Alias: is_network_owner.
declare function is_network_owner(part: BasePart): boolean
-- Returns the current __namecall method name.
declare function getnamecallmethod(): string
-- Returns an object's metatable, bypassing __metatable.
declare function getrawmetatable(object: any): { [any]: any }
-- Returns whether a table is marked read-only.
declare function isreadonly(table: { [any]: any }): boolean
-- Marks a table as read-only.
declare function makereadonly(table: { [any]: any }): ()
-- Marks a table as writable. Alias: makewriteable.
declare function makewritable(table: { [any]: any }): ()
-- Marks a table as writable. Alias: makewriteable.
declare function makewriteable(table: { [any]: any }): ()
-- Sets the current __namecall method name.
declare function setnamecallmethod(method: string): ()
-- Replaces an object's metatable directly.
declare function setrawmetatable(object: any, metatable: { [any]: any }): ()
-- Marks a table as read-only or writable.
declare function setreadonly(table: { [any]: any }, readonly: boolean): ()
-- Returns the current frame rate cap. A value of 0 means the cap is disabled.
declare function getfpscap(): number
-- Returns the executor's name and version. Alias: getexecutorname.
declare function identifyexecutor(): (string, string)
-- Returns the executor's name and version. Alias: getexecutorname.
declare function getexecutorname(): (string, string)
-- Queues a script to run after the next teleport to the current place. Alias: queueonteleport.
declare function queue_on_teleport(source: string): ()
-- Queues a script to run after the next teleport to the current place. Alias: queueonteleport.
declare function queueonteleport(source: string): ()
-- Sends an HTTP request from the executor and yields until it completes.
declare function request(options: RequestOptions): RequestResponse
-- Copies text to the system clipboard. Aliases: toclipboard, setrbxclipboard.
declare function setclipboard(text: string): ()
-- Copies text to the system clipboard. Aliases: toclipboard, setrbxclipboard.
declare function toclipboard(text: string): ()
-- Copies text to the system clipboard. Aliases: toclipboard, setrbxclipboard.
declare function setrbxclipboard(text: string): ()
-- Sets the frame rate cap. Use 0 to disable the cap.
declare function setfpscap(fps: number): ()
-- Sets the engine's secondsPerStep to speed up physics locally.
declare function settimescale(scale: number): ()
-- Reads a hidden property from an Instance.
declare function gethiddenproperty(instance: Instance, property: string): (any, boolean)
-- Returns the names of every property on an Instance.
declare function getproperties(instance: Instance): { string }
-- Returns the current thread's identity level. Aliases: getidentity, get_thread_identity, getthreadcontext.
declare function getthreadidentity(): number
-- Returns the current thread's identity level. Aliases: getidentity, get_thread_identity, getthreadcontext.
declare function getidentity(): number
-- Returns the current thread's identity level. Aliases: getidentity, get_thread_identity, getthreadcontext.
declare function get_thread_identity(): number
-- Returns the current thread's identity level. Aliases: getidentity, get_thread_identity, getthreadcontext.
declare function getthreadcontext(): number
-- Returns whether a property is scriptable.
declare function isscriptable(instance: Instance, property: string): boolean
-- Writes a hidden property on an Instance.
declare function sethiddenproperty(instance: Instance, property: string, value: any): boolean
-- Toggles the scriptable flag on a property.
declare function setscriptable(instance: Instance, property: string, scriptable: boolean): ()
-- Sets the current thread's identity level. Aliases: setidentity, set_thread_identity, setthreadcontext.
declare function setthreadidentity(identity: number): ()
-- Sets the current thread's identity level. Aliases: setidentity, set_thread_identity, setthreadcontext.
declare function setidentity(identity: number): ()
-- Sets the current thread's identity level. Aliases: setidentity, set_thread_identity, setthreadcontext.
declare function set_thread_identity(identity: number): ()
-- Sets the current thread's identity level. Aliases: setidentity, set_thread_identity, setthreadcontext.
declare function setthreadcontext(identity: number): ()
-- Decompiles a script and returns its source.
declare function decompile(script: Instance): string
-- Returns a script's compiled bytecode. Alias: getscriptbytecode.
declare function dumpstring(script: Instance): string
-- Returns a script's compiled bytecode. Alias: getscriptbytecode.
declare function getscriptbytecode(script: Instance): string
-- Returns the script that called the current thread.
declare function getcallingscript(): Instance
-- Returns all currently loaded ModuleScripts.
declare function getloadedmodules(): { Instance }
-- Returns a script's local environment table. Alias: getsenv.
declare function getmenv(script: Instance): { [any]: any }
-- Returns a script's local environment table. Alias: getsenv.
declare function getsenv(script: Instance): { [any]: any }
-- Returns all currently running scripts.
declare function getrunningscripts(): { Instance }
-- Returns a script's main closure. Alias: getscriptfunction.
declare function getscriptclosure(script: Instance): ((...any) -> ...any)
-- Returns a script's main closure. Alias: getscriptfunction.
declare function getscriptfunction(script: Instance): ((...any) -> ...any)
-- Returns the script a thread belongs to.
declare function getscriptfromthread(thread: thread): Instance
-- Returns a hash of a script's bytecode.
declare function getscripthash(script: Instance): string
-- Returns every script currently in memory.
declare function getscripts(): { Instance }
-- Returns whether a signal can replicate from the client.
declare function cansignalreplicate(signal: RBXScriptSignal<...any>): boolean
-- Fires a signal and runs its connected callbacks.
declare function firesignal(signal: RBXScriptSignal<...any>, ...: any): ()
-- Returns every connection attached to a signal. Alias: getconnections.
declare function getconnection(signal: RBXScriptSignal<...any>): { Connection }
-- Returns every connection attached to a signal. Alias: getconnections.
declare function getconnections(signal: RBXScriptSignal<...any>): { Connection }
-- Returns the argument type names for a signal.
declare function getsignalarguments(signal: RBXScriptSignal<...any>): { string }
-- Returns the argument names and types for a signal.
declare function getsignalargumentsinfo(signal: RBXScriptSignal<...any>): { { Name: string, Type: string } }
-- Returns every signal that can replicate from the client.
declare function getsignalwhitelist(): { { Event: string, Parent: string } }
-- Fires a signal and replicates it to the server.
declare function replicatesignal(signal: RBXScriptSignal<...any>, ...: any): ()
-- Returns every Actor that currently has a running Lua VM. Alias: get_actors.
declare function getactors(): { Actor }
-- Returns every Actor that currently has a running Lua VM. Alias: get_actors.
declare function get_actors(): { Actor }
-- Compiles and runs source inside an Actor VM, passing extra arguments to the script.
declare function run_on_actor(actor: Actor, source: string, ...: any): ()
-- Returns whether the current thread belongs to an Actor. Aliases: is_parallel, checkparallel.
declare function isparallel(): boolean
-- Returns whether the current thread belongs to an Actor. Aliases: is_parallel, checkparallel.
declare function is_parallel(): boolean
-- Returns whether the current thread belongs to an Actor. Aliases: is_parallel, checkparallel.
declare function checkparallel(): boolean
-- Creates a BindableEvent for communication with other VMs and returns its id and the event.
declare function create_comm_channel(): (number, BindableEvent)
-- Returns the BindableEvent for a communication channel id, or nil.
declare function get_comm_channel(id: number): BindableEvent?
-- Returns the current value of a fast flag as a string, or nil when the flag does not exist.
declare function getfflag(name: string): string?
-- Sets a fast flag to a boolean, number or string value.
declare function setfflag(name: string, value: boolean | number | string): boolean
-- Returns every fast flag that could be read from the engine.
declare function fflag_list(): { { name: string, type: string, value: string } }
-- Sends an HTTP request and yields until it completes. Aliases: request, http_request.
declare function http_request(options: RequestOptions): RequestResponse
-- Clicks the left mouse button.
declare function mouse1click(): ()
-- Presses the left mouse button.
declare function mouse1press(): ()
-- Releases the left mouse button.
declare function mouse1release(): ()
-- Clicks the right mouse button.
declare function mouse2click(): ()
-- Presses the right mouse button.
declare function mouse2press(): ()
-- Releases the right mouse button.
declare function mouse2release(): ()
-- Moves the cursor to an absolute screen position. Alias: movemouseabs.
declare function mousemoveabs(x: number, y: number): ()
-- Moves the cursor to an absolute screen position. Alias: movemouseabs.
declare function movemouseabs(x: number, y: number): ()
-- Moves the cursor by a relative amount. Alias: movemouserel.
declare function mousemoverel(x: number, y: number): ()
-- Moves the cursor by a relative amount. Alias: movemouserel.
declare function movemouserel(x: number, y: number): ()
-- Scrolls the mouse wheel by the given number of notches.
declare function mousescroll(notches: number): ()
-- Presses a key by key code or KeyCode value.
declare function keypress(key: number | EnumItem): ()
-- Releases a key by key code or KeyCode value.
declare function keyrelease(key: number | EnumItem): ()
-- Presses and releases a key by key code or KeyCode value.
declare function keyclick(key: number | EnumItem): ()
-- Returns whether the Roblox window is focused. Aliases: isgameactive, iswindowactive.
declare function isrbxactive(): boolean
-- Returns whether the Roblox window is focused. Aliases: isgameactive, iswindowactive.
declare function isgameactive(): boolean
-- Returns whether the Roblox window is focused. Aliases: isgameactive, iswindowactive.
declare function iswindowactive(): boolean
-- Shows a native message box and yields until a button is pressed.
declare function messagebox(text: string, caption: string?, flags: number?): number
-- Returns the thread that created the current hook thread, or nil.
declare function get_original_thread(): thread?
-- Returns the current local physics time scale.
declare function gettimescale(): number
declare debug: {
	-- Roblox's own
	info: (<R...>(thread, number, string) -> R...) & (<R...>(number, string) -> R...) & (<A..., R1..., R2...>((A...) -> R1..., string) -> R2...),
	traceback: ((string?, number?) -> string) & ((thread, string?, number?) -> string),
	profilebegin: (label: string) -> (),
	profileend: () -> (),
	getmemorycategory: () -> string,
	setmemorycategory: (tag: string) -> (),
	resetmemorycategory: () -> (),
	-- Relapse's
	-- Retrieves one constant from a function or stack level.
	getconstant: (func: ((...any) -> ...any) | number, index: number) -> number | string | boolean | nil,
	-- Retrieves all bytecode constants from a function or stack level.
	getconstants: (func: ((...any) -> ...any) | number) -> { number | string | boolean },
	-- Returns information about a function or stack level.
	getinfo: (func: ((...any) -> ...any) | number, options: string?) -> { [string]: any },
	-- Retrieves one nested prototype.
	getproto: (func: ((...any) -> ...any), index: number, active: boolean?) -> ((...any) -> ...any),
	-- Retrieves all nested function prototypes.
	getprotos: (func: ((...any) -> ...any)) -> { ((...any) -> ...any) },
	-- Retrieves a value from a given stack index.
	getstack: (level: number, index: number) -> any,
	-- Retrieves one upvalue from a function.
	getupvalue: (func: ((...any) -> ...any), index: number) -> any,
	-- Retrieves all upvalues from a function.
	getupvalues: (func: ((...any) -> ...any)) -> { any },
	-- Sets a constant in a function or stack level.
	setconstant: (func: ((...any) -> ...any) | number, index: number, value: any) -> (),
	-- Sets a value at a given stack index.
	setstack: (level: number, index: number, value: any) -> (),
	-- Sets an upvalue in a function.
	setupvalue: (func: ((...any) -> ...any), index: number, value: any) -> (),
}
declare Drawing: {
	-- Creates a new 2D drawing object by class name.
	new: (className: string) -> Drawing,
}
declare base64: {
	-- Decodes a Base64 string back to its original data. Aliases: base64_decode, base64.decode.
	decode: (data: string) -> string,
	-- Encodes data into a Base64 string. Aliases: base64_encode, base64.encode.
	encode: (data: string) -> string,
}
declare crypt: {
	-- Returns Base64-encoded random bytes. Defaults to 32 bytes.
	generatebytes: (length: number?) -> string,
	-- Returns a Base64-encoded 32 byte random key.
	generatekey: () -> string,
	-- Hashes data with the given digest algorithm and returns hex.
	hash: (data: string, algorithm: string) -> string,
	-- Encrypts data with AES and returns Base64 ciphertext, plus the IV when the mode uses one.
	encrypt: (data: string, key: string, iv: string?, mode: string?) -> (string, string?),
	-- Decrypts Base64 ciphertext produced by crypt.encrypt.
	decrypt: (ciphertext: string, key: string, iv: string?, mode: string?) -> string,
	-- Returns an HMAC for data. The algorithm defaults to sha256 and the format defaults to hex.
	hmac: (data: string, key: string, algorithm: string?, format: string?) -> string,
	-- Returns the requested number of random bytes.
	random: (count: number) -> string,
}
declare cache: {
	-- Removes an Instance from the instance cache.
	invalidate: (instance: Instance) -> (),
	-- Returns whether an Instance is present in the instance cache.
	iscached: (instance: Instance) -> boolean,
	-- Replaces the cached reference for an Instance.
	replace: (instance: Instance, replacement: Instance) -> (),
}
declare WebSocket: {
	-- Opens a WebSocket connection. The url must start with ws:// or wss://. Alias: websocket.connect.
	connect: (url: string) -> WebSocket,
}
declare websocket: {
	-- Opens a WebSocket connection. The url must start with ws:// or wss://. Alias: websocket.connect.
	connect: (url: string) -> WebSocket,
}
declare RelapseChannel: {
	-- Opens a named channel. Names must be 1 to 255 UTF-8 bytes and cannot start with @. Alias: Channel.new.
	new: (name: string) -> Channel,
}
declare Channel: {
	-- Opens a named channel. Names must be 1 to 255 UTF-8 bytes and cannot start with @. Alias: Channel.new.
	new: (name: string) -> Channel,
}
declare http: {
	-- Sends an HTTP request and yields until it completes. Aliases: request, http_request.
	request: (options: RequestOptions) -> RequestResponse,
}
declare oth: {
	-- Hooks a C closure with a Lua function and returns the hooked closure.
	hook: (target: ((...any) -> ...any), hook: ((...any) -> ...any)) -> ((...any) -> ...any),
	-- Removes the hook from a closure.
	unhook: (target: ((...any) -> ...any)) -> boolean,
	-- Returns the root callback for the current hook thread, or nil.
	get_root_callback: () -> ((...any) -> ...any)?,
	-- Returns whether the current thread was created by oth.
	is_hook_thread: () -> boolean,
}
declare raknet: {
	-- Registers a callback for incoming packets and returns its id.
	add_receive_hook: (callback: (packet: RakNetPacket) -> ()) -> number,
	-- Registers a callback for outgoing packets and returns its id.
	add_send_hook: (callback: (packet: RakNetPacket) -> ()) -> number,
	-- Removes an incoming packet hook by id.
	remove_receive_hook: (id: number) -> boolean,
	-- Removes an outgoing packet hook by id.
	remove_send_hook: (id: number) -> boolean,
	-- Sends raw bytes as one packet. Returns false when there is nothing to send.
	send: (data: string | buffer | { number }) -> boolean,
	-- Delivers raw bytes to the client as one incoming packet.
	receive: (data: string) -> boolean,
	-- Returns whether RakNet transport hooks are enabled.
	is_enabled: () -> boolean,
	-- Returns transport state and hook slot diagnostics.
	diagnostics: () -> { [string]: any },
}
declare RelapseSignal: {
	-- Creates a new signal. Alias: Signal.new.
	new: () -> Signal,
}
declare Signal: {
	-- Creates a new signal. Alias: Signal.new.
	new: () -> Signal,
}
