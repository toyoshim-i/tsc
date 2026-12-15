; ca65. Slot 8 is mirrored across all PRG windows during takeover.
; Unused bytes are BRK. All three vectors enter this code at $E000.
.org $e000
entry:  sei
        cld
        ldx #$ff
        txs
        inx
        stx $2000
        stx $2001
        stx $4010
        stx $4015
        lda #$40
        sta $4017
        jmp wait                 ; leave any lower PRG alias
wait:   lda $e100                ; 0 waiting, 1 legacy, 2 USB cartridge
        beq wait
        cmp #1
        beq launch
        bit $2002
v1:     bit $2002
        bpl v1
v2:     bit $2002
        bpl v2
        ; Give Core 1 time to remap the source before the next PRG fetch.
        ldx #source_end-source-1
stage:  lda source,x
        sta $0200,x
        dex
        bpl stage
        lda #0
        sta $2000
        sta $2001
        sta $00
        ldy #0
        ldx #0
bank:   txa
        and #3
        bne ready
        cpx $e104
        beq ready
        jsr $0200+(request-source) ; ask Core 0 to stage four more pages
await:  cpx $e104
        bne await
ready:  jsr $0200                ; CPU $8000 -> CHR source page
        stx $5020                ; PPU $0000 -> CHR destination page
        lda #$80
        sta $01
        sty $2006
        sty $2006
copy:   lda ($00),y
        sta $2007
        iny
        bne copy
        inc $01
        lda $01
        cmp #$a0
        bne copy
        inx
        cpx $e103
        bne bank
        sty $5020
        lda $e101
        sta $5021
        lda $e102
        sta $5024
launch: ldx #source-stub-1
move:   lda stub,x
        sta $0200,x
        dex
        bpl move
        jmp $0200
stub:   lda #$a5
        sta $5025                ; switch all PRG slots while executing RAM
        nop
        nop
        jmp ($fffc)
source: stx $5026
        nop
        rts
request: stx $5027
        nop
        rts
source_end:
end:
.assert end <= $e100, error, "loader overlaps mailbox"
