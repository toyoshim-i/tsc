; Self-contained iNES mapper 3 diagnostic. Assemble with ca65, link with
; ld65 -t none -D __STACKSTART__=65535. PRG is mirrored at $8000 and $C000.
.byte "NES",$1a,1,4,$31,0
.res 8,0
.org $c000
reset:  sei
        cld
        ldx #$ff
        txs
        inx
        stx $2000
        stx $2001
        bit $2002
wait1:  bit $2002
        bpl wait1
wait2:  bit $2002
        bpl wait2
        lda #$28                ; yellow
        jsr color
next:   txa
        sta banks,x             ; matching ROM byte on bus-conflict boards
        lda #0
        sta $2006
        sta $2006
        lda $2007               ; buffered read
        lda $2007
        cmp signatures,x
        bne fail
        inx
        cpx #4
        bne next
        lda #$2a                ; green
        bne done
fail:   lda #$16                ; red
done:   jsr color
hold:   jmp hold
color:  ldy #$3f
        sty $2006
        ldy #0
        sty $2006
        sta $2007
        sty $2006
        sty $2006
        rts
banks:  .byte 0,1,2,3
signatures: .byte $11,$22,$44,$88
.res $fffa-*, $ff
.word reset,reset,reset
.res 8192,$11
.res 8192,$22
.res 8192,$44
.res 8192,$88
