-- End-to-end tests of the app's AppleScript dictionary. Run through scripts/test_applescript.sh,
-- which fills in __APP__ and __DIR__ and launches the app with a throwaway config folder.
property failures : {}
property checks : 0

on check(label, actual, expected)
	set checks to checks + 1
	considering case
		if actual is not expected then set end of failures to label & ": expected " & my show(expected) & ", got " & my show(actual)
	end considering
end check

on show(v)
	try
		return v as text
	on error
		return "(unprintable)"
	end try
end show

on run
	set failures to {}
	set checks to 0
	set inDir to "__DIR__/in"
	set outDir to "__DIR__/out"
	set png to inDir & "/a.png"
	set jpg to inDir & "/b.jpg"

	with timeout of 120 seconds
		tell application "__APP__"
			clear queue

			-- presets and the toolbar choice
			my check("built-in presets", count of preset names, 21)
			set preset to "webp-smaller"
			my check("preset by id", preset, "WebP · Smaller")
			my check("preset sets format", output format, "webp")
			my check("preset sets quality", quality, "smaller")
			set output format to "JPEG"
			set quality to "visually lossless"
			my check("format by title", output format, "jpeg")
			my check("quality", quality, "visually lossless")
			set preset to ""
			my check("no preset", preset, "")

			-- output settings
			set preset to "webp-smaller"
			set destination to "alongside"
			my check("alongside", destination, "alongside")
			set destination to outDir
			my check("folder destination", destination, outDir)
			set originals to "keep"
			set suffix to "-x"
			my check("originals", originals, "keep")
			my check("suffix", suffix, "-x")
			reset options
			my check("reset destination", destination, "in place")
			set destination to outDir
			set preset to "webp-smaller"
			my check("choosing a preset drops changes", destination, "in place")

			-- queueing and processing
			set destination to outDir
			my check("add file and path", add images {POSIX file png, jpg}, 2)
			my check("duplicates are not added", add images png, 0)
			my check("queued count", count of queued images, 2)
			my check("waiting", status of every queued image, {"waiting", "waiting"})
			my check("not busy", busy, false)
			set summary to process images
			my check("processed", processed of summary, 2)
			my check("failed", failed of summary, 0)
			my check("got smaller", (new size of summary) < (original size of summary), true)
			my check("done", status of every queued image, {"done", "done"})
			set first_ to first queued image whose name is "a.png"
			my check("file path", file path of first_ ends with "/in/a.png", true)
			my check("output path", output path of first_ ends with "/out/a.webp", true)
			my check("row size", original size of first_ > 0, true)
			my check("by id", name of queued image id (id of first_), "a.png")
			my check("nothing left to do", processed of (process images), 0)
			my check("revert", revert compression, 2)

			-- errors
			try
				set preset to "nope"
				my check("unknown preset", "no error", "error")
			on error m
				my check("unknown preset", m contains "no preset named", true)
			end try
			try
				set output format to "bmp"
				my check("unknown format", "no error", "error")
			on error m
				my check("unknown format", m contains "Unknown format", true)
			end try
			try
				set quality to "best"
				my check("unknown quality", "no error", "error")
			on error m
				my check("unknown quality", m contains "Unknown quality", true)
			end try
			try
				set destination to "/no/such/folder"
				my check("missing folder", "no error", "error")
			on error m
				my check("missing folder", m contains "existing folder", true)
			end try
			try
				set originals to "shred"
				my check("bad originals", "no error", "error")
			on error m
				my check("bad originals", m contains "keep, trash or delete", true)
			end try
			try
				set suffix to "a/b"
				my check("bad suffix", "no error", "error")
			on error m
				my check("bad suffix", m contains "cannot contain", true)
			end try
			try
				add images "/no/such.png"
				my check("missing file", "no error", "error")
			on error m
				my check("missing file", m contains "No such file", true)
			end try

			-- folders, processing true and not waiting
			clear queue
			my check("cleared", count of queued images, 0)
			set preset to "webp-smaller"
			set destination to outDir
			add images inDir processing true
			repeat 100 times
				if not busy then exit repeat
				delay 0.2
			end repeat
			my check("add with processing", busy, false)
			my check("folder results", (count of (queued images whose status is "done")) ≥ 2, true)
			revert compression

			clear queue
			add images png
			process images waiting false
			stop processing
			repeat 100 times
				if not busy then exit repeat
				delay 0.2
			end repeat
			my check("stop", busy, false)

			-- the standard open command
			clear queue
			set automaticRows to count of queued images
			open POSIX file jpg
			delay 2
			my check("open adds a row", count of queued images, automaticRows + 1)

			quit
		end tell
	end timeout

	if failures is {} then return "PASS: " & checks & " checks"
	set AppleScript's text item delimiters to linefeed
	error "FAIL:" & linefeed & (failures as text) number 1
end run
