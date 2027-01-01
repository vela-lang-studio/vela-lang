; Keep whole UTF-8 scalars and map stray bytes to NUL. Every valid string is a fixed point.
(define-sort Text () (Array (_ BitVec 64) (_ BitVec 64)))
(define-fun octet ((s Text) (i (_ BitVec 64))) (_ BitVec 8)
  ((_ extract 7 0) (select s i)))
(define-fun continuation ((b (_ BitVec 8))) Bool
  (and (bvuge b #x80) (bvule b #xbf)))
(define-fun width ((s Text) (i (_ BitVec 64))) (_ BitVec 3)
  (let ((len (select s #xffffffffffffffff))
        (a (octet s i))
        (b (octet s (bvadd i #x0000000000000001)))
        (c (octet s (bvadd i #x0000000000000002)))
        (d (octet s (bvadd i #x0000000000000003))))
    (let ((remaining (bvsub len i)))
      (ite (bvuge i len) #b000
      (ite (bvult a #x80) #b001
      (ite (and (bvuge remaining #x0000000000000002)
                (bvuge a #xc2) (bvule a #xdf) (continuation b)) #b010
      (ite (and (bvuge remaining #x0000000000000003)
                (bvuge a #xe0) (bvule a #xef) (continuation b) (continuation c)
                (=> (= a #xe0) (bvuge b #xa0))
                (=> (= a #xed) (bvule b #x9f))) #b011
      (ite (and (bvuge remaining #x0000000000000004)
                (bvuge a #xf0) (bvule a #xf4) (continuation b) (continuation c) (continuation d)
                (=> (= a #xf0) (bvuge b #x90))
                (=> (= a #xf4) (bvule b #x8f))) #b100 #b000))))))))
(define-fun text_byte ((s Text) (i (_ BitVec 64))) (_ BitVec 64)
  (ite (or (bvugt (width s i) #b000)
           (bvugt (width s (bvsub i #x0000000000000001)) #b001)
           (bvugt (width s (bvsub i #x0000000000000002)) #b010)
           (bvugt (width s (bvsub i #x0000000000000003)) #b011))
       ((_ zero_extend 56) (octet s i)) #x0000000000000000))
