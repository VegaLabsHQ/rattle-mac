#!/bin/sh
# Takes the place of the official compiler. The first lines of a source are its interface: those that start with `pub` for the
# types and those that start with `struct` for the layouts. It logs when each step starts and ends, writes the command line to a
# file of its own, and looks for files beside the source that tell it what else to do.
folder=$(dirname "$0")/..
words=$*
step=$1
shift
while [ $# -gt 0 ]; do
    case $1 in
        --crate-name) name=$2 ;;
        --output) output=$2 ;;
        --codegen-output) layouts=$2 ;;
        --references-output) references=$2 ;;
        --if-io-tests) tested=$2 ;;
        --tests | --untracked | --sliced | --mir) shift; continue ;;
        --*) ;;
        *) root=$1; shift; continue ;;
    esac
    shift 2
done
# A shell writes a long line in parts, between which those of other steps could come.
echo "$words" > "$folder/words-$step-$name"
echo "start $step $name" >> "$folder/log"
case $step in logic | contracts | theorem | typing | verdict)
    # The proof checker would trust what is in here.
    if [ -e "$output.cache" ]; then echo "a cache was left for $step $name" >&2; exit 3; fi
    mkdir "$output.cache" && echo "of $step" > "$output.cache/entry"
    ;;
esac
beside=$(dirname "$root")
if [ -f "$beside/$step.sh" ]; then . "$beside/$step.sh"; fi
case $step in
    interface)
        grep '^pub' "$root" > "$output"
        grep '^struct' "$root" > "$layouts"
        ;;
    bodies)
        if [ -f "$beside/$name.bodies" ]; then
            cat "$beside/$name.bodies" > "$output"
        elif [ -f "$folder/library/$name.bodies" ]; then
            # A crate that takes the place of one of the library's
            cat "$folder/library/$name.bodies" > "$output"
        elif [ -n "$tested" ]; then
            # This is what the harness for tests with `io` clauses is if there are none.
            : > "$output"
        else
            cat "$root" > "$output"
        fi
        if [ -n "$references" ]; then
            if [ -f "$beside/$name.references" ]; then own=$beside/$name; else own=$folder/no; fi
            cat "$own.references" > "$references"
        fi
        ;;
    test-list)
        cat "$beside/$name.tests" > "$output"
        ;;
    logic)
        mkdir -p "$output" "$output/deep"
        echo "checked $name" > "$output/deep/$name"
        ;;
    contracts)
        # Of the sources, these count: those that others are compiled with, and what this one promises.
        grep '^pub\|^promise' "$root" > "$output"
        for end in below layouts records; do echo "the $end of $name" > "$output.$end"; done
        ;;
    theorem | typing) cat "$root" > "$output" ;;
    verdict)
        # The one of the program is last. Beside its proofs a test may have put the file to give.
        given=$(dirname "$output")/given
        if [ -f "$given" ]; then cat "$given" > "$output"; else cat "$root" > "$output"; fi
        if [ -f "$given.axioms" ]; then cat "$given.axioms" > "$output.axioms"; fi
        ;;
esac
echo "end $step $name" >> "$folder/log"
