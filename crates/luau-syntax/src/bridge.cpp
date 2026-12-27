// SPDX-License-Identifier: MIT
#include "Luau/Parser.h"

#include <cstdint>
#include <cstring>

struct Place
{
    uint32_t start_line, start_column, end_line, end_column;
};

extern "C" void luau_syntax_check(
    const char* source, size_t length, void* context, void (*found)(void* context, Place place, const char* text, size_t length))
{
    try
    {
        Luau::Allocator allocator;
        Luau::AstNameTable names(allocator);
        Luau::ParseResult result = Luau::Parser::parse(source, length, names, allocator);
        for (const Luau::ParseError& error : result.errors)
        {
            const Luau::Location& at = error.getLocation();
            const std::string& text = error.getMessage();
            found(context, {at.begin.line, at.begin.column, at.end.line, at.end.column}, text.data(), text.size());
        }
    }
    catch (...)
    {
        // Out of memory or the like: no list is better than a crash.
    }
}
